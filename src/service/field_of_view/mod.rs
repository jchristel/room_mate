//! What a person standing at a point can see, and what the walls hide: a field of view at an eye height, on one storey.
//!
//! Transport-agnostic like every `service` module: the HTTP handler and the MCP tool are thin adapters over
//! `assemble_field_of_view`.
//!
//! **The question is plan visibility at one height.** From an eye point (a room, and optionally a point in it) at an eye
//! height above that room's floor (1.7 m by default), how far can the eye see in every direction, out to `range_mm`? The
//! answer is a star-shaped polygon in the plan frame (feet, y up, like every plan geometry here), the rooms it covers and
//! how much of each, and the walls that stop the view.
//!
//! **A wall hides only what its solid spans at the eye's height.** A wall is an obstacle when the eye's height lies
//! between the bottom of its solid and the top of it. The heights are the ones the exporter measured
//! (`Surface::z_base`, `z_top_min`, `z_top_max`, feet above the wall's own level), put on the same axis as the eye by the
//! level's elevation: a low wall (a balustrade, a half wall) does not hide a 1.7 m eye, and a wall on the storey below
//! whose top is higher than the floor above does. A wall whose top follows a roof has a lowest and a highest point; the eye
//! between the two means the wall blocks over part of its length, which is answered as blocking (the cautious way for a
//! question about what can be seen) and reported as `uncertain` against that wall.
//!
//! **A wall pushed before the heights were measured has none**, and is then taken to block when it stands on the eye's own
//! storey and to be ignored otherwise. That is a guess about walls the producer did not describe, so the answer counts
//! them (`walls_without_heights`) and says so in `note`: a re-export fixes it.
//!
//! **Doors and windows are already cut out of the walls.** `assemble_surfaces` subtracts every door and window footprint on a
//! wall's storey from its underside (so the plan shows the opening), which is what makes a doorway a gap a ray passes
//! through, and a window one too: glass is seen through, which is right at standing height for an ordinary window and wrong for
//! a high or a low one (their heights are not on the wire). `Look::doors_open` false puts the door footprints back as walls
//! (`close_doors`), so a person behind a shut door sees nothing past it. Windows stay see-through either way.
//!
//! **The method is a fan of rays**, `rays` evenly spaced round the eye, each cast against the footprint edges of every
//! blocking wall in range, and the first hit (or the range) is the ray's length. The polygon joins the ends of the rays.
//! It is simple and bounded (a ray against a few thousand edges), and its error is the angle between rays: at 720 rays
//! a 0.9 m doorway is seen from 30 m away. The exact alternative is the angular sweep over the edges' endpoints
//! (Asano et al., "Visibility of disjoint polygons", Algorithmica 1986; the isovist of Benedikt, "To take hold of
//! space", Environment and Planning B 1979); it was not chosen because the rays also give "what stopped this one" for free.
//!
//! **Not modelled, and stated:** furniture and columns that are not walls, glass, doors that are shut, and anything above
//! or below the eye (the view is at one height, not a volume). A room's coverage is the share of its outline the polygon
//! covers on the eye's storey; another storey is not looked into.
//!
//! **Why this stays one module past the trigger:** the stages share one `Sight` and one set of edges, and most of the length is
//! this header; `cast_fan` is the seam if it grows.
//!
//! Ideas only; no text or code from those works is reproduced.

use geo::{Area, BooleanOps, Coord, LineString, Polygon};
use serde::Serialize;

use crate::contract::{DoorPayload, Level, Point2D, WallPayload};
use crate::state::AppState;

use super::connectivity::{self, build_graph, outlines, ConnectivityScope, Endpoint};
use super::openings::{assemble_openings, OpeningKind, OpeningScope};
use super::room_locator::{outline_of, RoomRef};
use super::surfaces::{assemble_surfaces, SurfaceScope};
use super::ServiceError;

pub const SCHEMA_VERSION: u32 = 1;

const MM_PER_FT: f64 = 304.8;
const SQ_FT_PER_SQ_M: f64 = 10.763_910_416_709_722;

/// The eye height above the floor when none is asked: a standing adult's, in mm.
pub const DEFAULT_EYE_HEIGHT_MM: f64 = 1_700.0;
const MAX_EYE_HEIGHT_MM: f64 = 10_000.0;
/// The range when none is asked, and the most that can be: a kilometre is past any room-to-room view.
pub const DEFAULT_RANGE_MM: f64 = 30_000.0;
const MAX_RANGE_MM: f64 = 1_000_000.0;
pub const DEFAULT_RAYS: usize = 720;
const MIN_RAYS: usize = 90;
const MAX_RAYS: usize = 7_200;
/// The most walls listed as blockers, nearest-first by how many rays they stop.
const MAX_BLOCKERS: usize = 100;
/// A room seen less than this share of is left out of the list: a sliver of a doorway's view is not "seen".
const MIN_VISIBLE_FRACTION: f64 = 0.001;
/// Two levels this close (mm) are one storey.
const SAME_STOREY_MM: f64 = 100.0;

/// How the eye looks: checked numbers, and whether the doors are open (they are by default: see the module header).
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub eye_height_mm: f64,
    pub range_mm: f64,
    pub rays: usize,
    /// Doors on the eye's storey let the view through. Closed, a door is the wall it sits in.
    pub doors_open: bool,
}

/// The numbers a caller sends, checked once for both front doors. Eye height and range in mm; `rays` the fan's size.
pub fn params(
    eye_height_mm: Option<f64>,
    range_mm: Option<f64>,
    rays: Option<usize>,
    doors_open: Option<bool>,
) -> Result<Look, ServiceError> {
    let eye = eye_height_mm.unwrap_or(DEFAULT_EYE_HEIGHT_MM);
    if !eye.is_finite() || !(0.0..=MAX_EYE_HEIGHT_MM).contains(&eye) {
        return Err(ServiceError::Invalid(format!(
            "eye_height_mm must be between 0 and {MAX_EYE_HEIGHT_MM}, not {eye}"
        )));
    }
    let range = range_mm.unwrap_or(DEFAULT_RANGE_MM);
    if !range.is_finite() || range <= 0.0 || range > MAX_RANGE_MM {
        return Err(ServiceError::Invalid(format!(
            "range_mm must be above 0 and at most {MAX_RANGE_MM}, not {range}"
        )));
    }
    let rays = rays.unwrap_or(DEFAULT_RAYS);
    if !(MIN_RAYS..=MAX_RAYS).contains(&rays) {
        return Err(ServiceError::Invalid(format!(
            "rays must be between {MIN_RAYS} and {MAX_RAYS}, not {rays}"
        )));
    }
    Ok(Look {
        eye_height_mm: eye,
        range_mm: range,
        rays,
        doors_open: doors_open.unwrap_or(true),
    })
}

/// The eye as a caller names it: a room, the model when the id exists in several, and where in the room (both coordinates
/// or neither; neither is the room's centre).
pub fn eye(room_id: &str, model_id: Option<&str>, x: Option<f64>, y: Option<f64>) -> Result<Endpoint, ServiceError> {
    let room_id = room_id.trim();
    if room_id.is_empty() {
        return Err(ServiceError::Invalid("the eye needs a room_id".to_string()));
    }
    Ok(Endpoint {
        model_id: model_id.map(str::trim).filter(|m| !m.is_empty()).map(str::to_string),
        room_id: room_id.to_string(),
        at: connectivity::point(x, y, "eye")?,
    })
}

/// What narrows the read.
#[derive(Default)]
pub struct FovScope<'a> {
    pub building: Option<&'a str>,
    pub milestone: Option<&'a str>,
}

// ================================ wire shape ================================

#[derive(Serialize)]
pub struct FieldOfView {
    pub schema_version: u32,
    pub revision: String,
    pub eye: Eye,
    pub range_mm: f64,
    pub rays: usize,
    /// Whether doors on the eye's storey let the view through.
    pub doors_open: bool,
    /// The visible region's outline, in the plan frame (feet, y up): the eye, then the end of each ray in turn.
    pub polygon: Vec<Point2D>,
    pub visible_area_m2: f64,
    /// The longest and shortest ray, in mm. A shortest ray of a few hundred is the eye standing against a wall.
    pub farthest_mm: f64,
    pub nearest_mm: f64,
    /// Rays that reached the range without meeting a wall, and rays a wall stopped.
    pub open_rays: usize,
    pub blocked_rays: usize,
    /// False when no walls have ever been pushed: the view is then a circle of `range_mm` and says nothing about walls.
    pub walls_pushed: bool,
    /// Walls whose footprint lay within range of the eye, and how many of them block at this eye height.
    pub walls_in_range: usize,
    pub walls_blocking: usize,
    /// Walls pushed before heights were measured: taken to block when on the eye's own storey. See the module header.
    pub walls_without_heights: usize,
    /// The rooms on the eye's storey the view covers, most covered first.
    pub rooms: Vec<VisibleRoom>,
    /// The walls that stopped rays, by how many.
    pub blockers: Vec<Blocker>,
    /// What is special about this answer (no walls, walls taken on trust), or absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What the method never models; the same every time. See `LIMITS`.
    pub limits: &'static str,
}

#[derive(Serialize)]
pub struct Eye {
    #[serde(flatten)]
    pub room: RoomRef,
    pub name: String,
    pub level_id: String,
    pub at: Point2D,
    /// Above the room's floor, as asked.
    pub height_mm: f64,
    /// The eye on the shared elevation axis the walls are put on: the level's elevation plus `height_mm`.
    pub z_mm: f64,
}

#[derive(Serialize)]
pub struct VisibleRoom {
    #[serde(flatten)]
    pub room: RoomRef,
    pub name: String,
    pub visible_fraction: f64,
    pub visible_area_m2: f64,
}

#[derive(Serialize)]
pub struct Blocker {
    pub wall_id: String,
    pub model_id: String,
    /// How many rays this wall stopped.
    pub rays: usize,
    /// The eye's height is between the wall's lowest and highest top, so it hides part of its length only. See the module
    /// header; it is counted as blocking.
    pub uncertain: bool,
}

// ================================ the read ================================

/// One footprint edge of a wall that blocks at the eye's height.
struct Edge {
    a: (f64, f64),
    b: (f64, f64),
    wall: usize,
}

/// What the eye's height does against one wall.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Blocks,
    /// Between the wall's lowest and highest top.
    Partly,
    Passes,
    /// No heights on the wall; stands on the eye's storey (taken to block) or does not (ignored).
    Unmeasured(bool),
}

fn verdict(eye_z_mm: f64, floor_mm: f64, wall: &crate::contract::Surface, wall_floor_mm: f64) -> Verdict {
    let (Some(base), Some(top_min), Some(top_max)) = (wall.z_base, wall.z_top_min, wall.z_top_max) else {
        return Verdict::Unmeasured((wall_floor_mm - floor_mm).abs() < 1.0);
    };
    let (base, top_min, top_max) = (
        wall_floor_mm + base * MM_PER_FT,
        wall_floor_mm + top_min * MM_PER_FT,
        wall_floor_mm + top_max * MM_PER_FT,
    );
    if eye_z_mm < base || eye_z_mm > top_max {
        Verdict::Passes
    } else if eye_z_mm <= top_min {
        Verdict::Blocks
    } else {
        Verdict::Partly
    }
}

/// Where a ray from `o` along `d` first meets segment `a`-`b`, as a distance along the ray (`d` is a unit vector).
fn hit(o: (f64, f64), d: (f64, f64), a: (f64, f64), b: (f64, f64)) -> Option<f64> {
    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
    let denom = d.0 * ey - d.1 * ex;
    if denom.abs() < 1e-12 {
        return None; // parallel
    }
    let (ox, oy) = (a.0 - o.0, a.1 - o.1);
    let t = (ox * ey - oy * ex) / denom;
    let u = (ox * d.1 - oy * d.0) / denom;
    (t > 1e-9 && (0.0..=1.0).contains(&u)).then_some(t)
}

fn ring_edges(points: &[Point2D], wall: usize, out: &mut Vec<Edge>) {
    for i in 0..points.len() {
        let (p, q) = (&points[i], &points[(i + 1) % points.len()]);
        out.push(Edge { a: (p.x, p.y), b: (q.x, q.y), wall });
    }
}

fn polygon_of(points: &[Point2D]) -> Polygon<f64> {
    Polygon::new(points.iter().map(|p| Coord { x: p.x, y: p.y }).collect::<LineString<f64>>(), vec![])
}

fn level_elevation(levels: &[Level], id: &str) -> Option<f64> {
    levels.iter().find(|l| l.id == id).map(|l| l.elevation)
}

/// The walls that block at the eye's height, as edges, and the counts the answer reports.
struct Blocking {
    pushed: bool,
    revision: Option<String>,
    edges: Vec<Edge>,
    /// `(wall id, model id, verdict)`, indexed by `Edge::wall`.
    walls: Vec<(String, String, Verdict)>,
    in_range: usize,
    blocking: usize,
    unmeasured: usize,
}

/// Where the eye is on the shared axis, and how far it looks.
struct Sight {
    origin: (f64, f64),
    floor_mm: f64,
    eye_z_mm: f64,
    range_ft: f64,
}

fn blocking_walls(
    state: &AppState,
    project: &str,
    milestone: Option<&str>,
    sight: &Sight,
) -> Result<Blocking, ServiceError> {
    let assembled =
        assemble_surfaces::<WallPayload>(state, &SurfaceScope { project: Some(project), milestone, storeys: None })?;
    let mut out = Blocking {
        pushed: assembled.is_some(),
        revision: None,
        edges: Vec::new(),
        walls: Vec::new(),
        in_range: 0,
        blocking: 0,
        unmeasured: 0,
    };
    let Some(assembled) = assembled else {
        return Ok(out);
    };
    out.revision = Some(assembled.revision.clone());
    let (origin, reach) = (sight.origin, sight.range_ft + 1.0);
    for response in &assembled.surfaces {
        let wall = &response.surface;
        let Some(wall_floor_mm) = assembled
            .levels_by_model
            .get(&response.model_id)
            .and_then(|l| level_elevation(l, &wall.level_id))
        else {
            continue;
        };
        // Within range of the eye at all? Cheap box test before any edge is made.
        let near = wall
            .polygons
            .iter()
            .flat_map(|p| &p.loops)
            .flat_map(|l| &l.points)
            .any(|p| (p.x - origin.0).abs() <= reach && (p.y - origin.1).abs() <= reach);
        if !near {
            continue;
        }
        out.in_range += 1;
        let v = verdict(sight.eye_z_mm, sight.floor_mm, wall, wall_floor_mm);
        match v {
            Verdict::Passes | Verdict::Unmeasured(false) => continue,
            Verdict::Unmeasured(true) => {
                out.unmeasured += 1;
                out.blocking += 1;
            }
            Verdict::Blocks | Verdict::Partly => out.blocking += 1,
        }
        let index = out.walls.len();
        out.walls.push((wall.id.clone(), response.model_id.clone(), v));
        for piece in &wall.polygons {
            for l in &piece.loops {
                ring_edges(&l.points, index, &mut out.edges);
            }
        }
    }
    Ok(out)
}

/// Put the doors on the eye's storey back as walls: the surfaces read has cut them out, and a shut door hides what is behind it.
fn close_doors(
    state: &AppState,
    project: &str,
    milestone: Option<&str>,
    floor_mm: f64,
    blocking: &mut Blocking,
) -> Result<(), ServiceError> {
    let scope = OpeningScope { project: Some(project), milestone, ..Default::default() };
    let Some(assembled) = assemble_openings::<DoorPayload>(state, OpeningKind::Doors, &scope)? else {
        return Ok(());
    };
    for d in &assembled.openings {
        let on_storey = assembled
            .levels_by_model
            .get(&d.model_id)
            .and_then(|l| level_elevation(l, &d.door.level_id))
            .is_some_and(|e| (e - floor_mm).abs() < SAME_STOREY_MM);
        let Some(footprint) = d.door.loops.first().filter(|l| on_storey && l.points.len() >= 3) else {
            continue;
        };
        let index = blocking.walls.len();
        blocking.walls.push((format!("door {}", d.door.id), d.model_id.clone(), Verdict::Blocks));
        blocking.blocking += 1;
        ring_edges(&footprint.points, index, &mut blocking.edges);
    }
    Ok(())
}

/// The fan: where each ray ended, and what stopped it.
struct Fan {
    polygon: Vec<Point2D>,
    stopped_by: Vec<usize>,
    farthest_mm: f64,
    nearest_mm: f64,
    open: usize,
    blocked: usize,
}

fn cast_fan(sight: &Sight, edges: &[Edge], walls: usize, rays: usize) -> Fan {
    let origin = sight.origin;
    let mut fan = Fan {
        polygon: vec![Point2D { x: origin.0, y: origin.1 }],
        stopped_by: vec![0; walls],
        farthest_mm: 0.0,
        nearest_mm: f64::INFINITY,
        open: 0,
        blocked: 0,
    };
    for k in 0..rays {
        let angle = std::f64::consts::TAU * (k as f64) / (rays as f64);
        let d = (angle.cos(), angle.sin());
        let (mut best, mut by) = (sight.range_ft, None);
        for e in edges {
            let Some(t) = hit(origin, d, e.a, e.b).filter(|t| *t < best) else {
                continue;
            };
            best = t;
            by = Some(e.wall);
        }
        match by {
            Some(w) => {
                fan.stopped_by[w] += 1;
                fan.blocked += 1;
            }
            None => fan.open += 1,
        }
        let mm = best * MM_PER_FT;
        fan.farthest_mm = fan.farthest_mm.max(mm);
        fan.nearest_mm = fan.nearest_mm.min(mm);
        fan.polygon.push(Point2D { x: origin.0 + d.0 * best, y: origin.1 + d.1 * best });
    }
    fan
}

/// The rooms of the eye's storey the visible region covers, most covered first.
fn visible_rooms(
    graph: &connectivity::GraphParts,
    outlines: &[Option<&crate::contract::Room>],
    visible: &Polygon<f64>,
    level_id: &str,
) -> Vec<VisibleRoom> {
    let mut rooms = Vec::new();
    for (i, other) in graph.nodes.iter().enumerate() {
        if other.level_id != level_id {
            continue;
        }
        let Some(outline) = outlines[i].and_then(outline_of) else {
            continue;
        };
        let area = outline.unsigned_area();
        if area <= 0.0 {
            continue;
        }
        let seen = visible.intersection(&outline).unsigned_area();
        let fraction = (seen / area).clamp(0.0, 1.0);
        if fraction >= MIN_VISIBLE_FRACTION {
            rooms.push(VisibleRoom {
                room: other.room.clone(),
                name: other.name.clone(),
                visible_fraction: (fraction * 1000.0).round() / 1000.0,
                visible_area_m2: ((seen / SQ_FT_PER_SQ_M) * 100.0).round() / 100.0,
            });
        }
    }
    rooms.sort_by(|a, b| b.visible_fraction.total_cmp(&a.visible_fraction).then_with(|| a.room.cmp(&b.room)));
    rooms
}

fn blockers_of(blocking: &Blocking, stopped_by: &[usize]) -> Vec<Blocker> {
    let mut blockers: Vec<Blocker> = blocking
        .walls
        .iter()
        .zip(stopped_by)
        .filter(|(_, n)| **n > 0)
        .map(|((id, model, v), n)| Blocker {
            wall_id: id.clone(),
            model_id: model.clone(),
            rays: *n,
            uncertain: *v == Verdict::Partly,
        })
        .collect();
    blockers.sort_by(|a, b| {
        b.rays
            .cmp(&a.rays)
            .then_with(|| (&a.model_id, &a.wall_id).cmp(&(&b.model_id, &b.wall_id)))
    });
    blockers.truncate(MAX_BLOCKERS);
    blockers
}

/// What is true of THIS answer and a reader should know: no walls, or walls taken on trust. `None` when nothing is.
fn note_of(blocking: &Blocking) -> Option<String> {
    let mut notes: Vec<String> = Vec::new();
    if !blocking.pushed {
        notes.push(
            "no walls have been pushed for this project, so nothing hides anything: the view is a circle".to_string(),
        );
    }
    if blocking.unmeasured > 0 {
        notes.push(format!(
            "{} wall(s) on this storey were pushed without heights and are taken to block; re-export walls to measure them",
            blocking.unmeasured
        ));
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// What the method never models, the same for every answer: kept apart from `note` so a front end can show it once, behind a
/// help control, and keep `note` for what is special about this answer.
const LIMITS: &str = "doors and windows are gaps in the walls (doors are walls when `doors_open` is false); furniture, columns that are not walls, glass that blocks and anything above or below the eye are not modelled";

/// The field of view from `eye`, or `None` when no rooms have ever been pushed.
pub fn assemble_field_of_view(
    state: &AppState,
    project: &str,
    scope: &FovScope<'_>,
    eye: &Endpoint,
    look: &Look,
) -> Result<Option<FieldOfView>, ServiceError> {
    let Look { eye_height_mm, range_mm, rays, doors_open } = *look;
    let graph_scope = ConnectivityScope { building: scope.building, milestone: scope.milestone, ..Default::default() };
    let Some(graph) = build_graph(state, project, &graph_scope)? else {
        return Ok(None);
    };
    let node_index = connectivity::resolve(&graph.nodes, eye, "eye")?;
    let node = &graph.nodes[node_index];
    let room_outlines = outlines(&graph.rooms, &graph.nodes);
    let own_outline = room_outlines[node_index]
        .and_then(outline_of)
        .ok_or_else(|| ServiceError::Invalid(format!("room {} has no outline to stand in", node.room.room_id)))?;

    let at = eye.at.unwrap_or(node.centroid);
    let point = geo::Point::new(at.x, at.y);
    if !geo::Intersects::intersects(&own_outline, &point) {
        return Err(ServiceError::Invalid(format!(
            "the eye point ({:.2}, {:.2}) is outside room {}: give a point inside it, or none for its centre",
            at.x, at.y, node.room.room_id
        )));
    }
    let floor_mm = level_elevation(&graph.rooms.levels, &node.level_id).ok_or_else(|| {
        ServiceError::Invalid(format!("the eye's level {} has no elevation on the server", node.level_id))
    })?;
    let sight = Sight {
        origin: (at.x, at.y),
        floor_mm,
        eye_z_mm: floor_mm + eye_height_mm,
        range_ft: range_mm / MM_PER_FT,
    };

    let mut blocking = blocking_walls(state, project, scope.milestone, &sight)?;
    if !doors_open {
        close_doors(state, project, scope.milestone, floor_mm, &mut blocking)?;
    }
    let fan = cast_fan(&sight, &blocking.edges, blocking.walls.len(), rays);
    let visible = polygon_of(&fan.polygon);
    let visible_ft2 = visible.unsigned_area();

    Ok(Some(FieldOfView {
        schema_version: SCHEMA_VERSION,
        revision: match &blocking.revision {
            Some(r) => format!("{}.{r}", graph.revision),
            None => graph.revision.clone(),
        },
        eye: Eye {
            room: node.room.clone(),
            name: node.name.clone(),
            level_id: node.level_id.clone(),
            at,
            height_mm: eye_height_mm,
            z_mm: sight.eye_z_mm,
        },
        range_mm,
        rays,
        doors_open,
        visible_area_m2: (visible_ft2 / SQ_FT_PER_SQ_M * 100.0).round() / 100.0,
        farthest_mm: fan.farthest_mm.round(),
        nearest_mm: if fan.nearest_mm.is_finite() { fan.nearest_mm.round() } else { 0.0 },
        open_rays: fan.open,
        blocked_rays: fan.blocked,
        walls_pushed: blocking.pushed,
        walls_in_range: blocking.in_range,
        walls_blocking: blocking.blocking,
        walls_without_heights: blocking.unmeasured,
        rooms: visible_rooms(&graph, &room_outlines, &visible, &node.level_id),
        blockers: blockers_of(&blocking, &fan.stopped_by),
        note: note_of(&blocking),
        limits: LIMITS,
        polygon: fan.polygon,
    }))
}

#[cfg(test)]
mod tests;
