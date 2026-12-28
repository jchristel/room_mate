//! `/ceilings` and `/floors` fetch-side derive logic: scoping, placement, and
//! the geometric room attribution that is these entities' whole reason for
//! existing. The geometry itself is `service::surface_attribution`.
//!
//! One assembly for both, on the `service::openings` pattern: the things that
//! vary between a ceilings read and a floors read -- the storage kind, the
//! milestone pin map and the schema version -- are lookups on
//! [`SurfaceKind`], so nothing here says `if floors`. What would change a serde
//! key (the list name on the response) is the only thing split, into
//! [`CeilingsResult`] and [`FloorsResult`].
//!
//! The room polygons come from [`entity_scope::build_candidates`] rather than a
//! second read of the store, which is what keeps them **exactly the rooms
//! `/rooms` is serving** under the same milestone. A separate reader would
//! answer a different question about one building the moment a milestone was
//! pinned, and nothing would say so.
//!
//! ## What is derived and what is stored
//!
//! Nothing here is stored. Attribution is recomputed on every read, exactly as
//! `[doors] room_attribution` is, and for the same reason: changing the rule
//! changes every answer and rewrites nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;

use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon};

use crate::contract::PropertyPresence;
use crate::contract::{
    CeilingPayload, FloorPayload, Level, Loop, Point2D, PropertyMap, Surface, SurfaceEnvelope, SurfacePolygon,
    WallPayload,
};
use crate::settings::{BuiltinPropertyDef, RoomResolution};
use crate::state::{AppState, ModelKey};
use crate::storage::SnapshotKind;

use super::room_locator::RoomRef;
use super::rooms::FilterTarget;
use super::surface_attribution::{attribute, SurfaceRoom};
use super::{entity_scope, ServiceError};

/// Which surface entity a read or a push addresses.
///
/// The assembly is generic over the payload type and takes this separately,
/// so in principle `Floors` could be passed with `CeilingPayload`. The pairing
/// is made once, in [`SurfaceKind::of`], from the payload type -- so a caller
/// never names both, and there is nowhere to write the mismatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    Ceilings,
    Floors,
    Walls,
}

/// The payload type's own kind -- the one place a payload and a
/// [`SurfaceKind`] are paired.
pub trait SurfacePayloadKind: SurfaceEnvelope {
    const KIND: SurfaceKind;
}

impl SurfacePayloadKind for CeilingPayload {
    const KIND: SurfaceKind = SurfaceKind::Ceilings;
}

impl SurfacePayloadKind for FloorPayload {
    const KIND: SurfaceKind = SurfaceKind::Floors;
}

impl SurfacePayloadKind for WallPayload {
    const KIND: SurfaceKind = SurfaceKind::Walls;
}

impl SurfaceKind {
    pub fn of<P: SurfacePayloadKind>() -> Self {
        P::KIND
    }

    pub fn snapshot_kind(self) -> SnapshotKind {
        match self {
            SurfaceKind::Ceilings => SnapshotKind::Ceilings,
            SurfaceKind::Floors => SnapshotKind::Floors,
            SurfaceKind::Walls => SnapshotKind::Walls,
        }
    }

    /// The schema version a push of this entity must carry. Each entity
    /// versions independently, sharing a record or not.
    pub fn supported_schema(self) -> u32 {
        match self {
            SurfaceKind::Ceilings => crate::contract::SUPPORTED_CEILING_SCHEMA,
            SurfaceKind::Floors => crate::contract::SUPPORTED_FLOOR_SCHEMA,
            SurfaceKind::Walls => crate::contract::SUPPORTED_WALL_SCHEMA,
        }
    }

    /// Singular, for a log line or an error message.
    pub fn element_label(self) -> &'static str {
        match self {
            SurfaceKind::Ceilings => "ceiling",
            SurfaceKind::Floors => "floor",
            SurfaceKind::Walls => "wall",
        }
    }
}

/// One ceiling or floor as served.
#[derive(Debug, Clone, Serialize)]
pub struct SurfaceResponse {
    #[serde(flatten)]
    pub surface: Surface,
    /// This surface's row in the result's `type_property_sets`. See
    /// `OpeningResponse::type_properties_ref`, which this mirrors exactly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_properties_ref: Option<u32>,
    pub project_id: String,
    /// The model that owns the surface — which is not necessarily the model
    /// that owns the rooms in `rooms` below, though on every document measured
    /// so far it is.
    pub model_id: String,
    pub source: String,

    /// Every room this surface lies over, largest overlap first.
    ///
    /// **Empty means unattributed, and that is a reported state.** A ceiling
    /// over a stairwell, an external soffit, a slab on a level that carries no
    /// rooms at all legitimately belongs to nothing — 8 of House A's 30
    /// ceilings. Never an error, and not on its own a
    /// finding.
    pub rooms: Vec<SurfaceRoom>,
}

/// A surface resolves its own two property tiers plus a small set of
/// intrinsics — the same vocabulary a door or an item answers, so a column
/// name that projects on one entity projects on every other.
///
/// **Reference sources are absent rather than unsupported**: no source declares
/// `entity = "ceilings"` today, and answering `Absent` is what a room gives for
/// a source it did not match, so the day one is declared the same name starts
/// resolving instead of changing meaning.
impl FilterTarget for SurfaceResponse {
    fn presence(&self, source: Option<&str>, property: &str, builtin_defs: &[BuiltinPropertyDef]) -> PropertyPresence {
        /// A surface's own struct fields always exist, so blank collapses to
        /// `Empty`, never `Absent`.
        fn intrinsic(value: Option<&str>) -> PropertyPresence {
            match value {
                None => PropertyPresence::Absent,
                Some("") => PropertyPresence::Empty,
                Some(v) => PropertyPresence::Present(v.to_string()),
            }
        }

        match source {
            Some(_) => PropertyPresence::Absent,
            None => match property {
                "$id" => intrinsic(Some(&self.surface.id)),
                "$type_name" => intrinsic(self.surface.type_name.as_deref()),
                "$type_id" => intrinsic(self.surface.type_id.as_deref()),
                "$level_id" => intrinsic(Some(&self.surface.level_id)),
                "$model_id" => intrinsic(Some(&self.model_id)),
                // Read from Revit, never re-derived, and the field a floors
                // report filters on to tell a finish from a roof build-up.
                "$height_offset" => match self.surface.height_offset {
                    Some(v) => PropertyPresence::Present(format!("{v:.3}")),
                    None => PropertyPresence::Absent,
                },
                canonical => crate::contract::property_presence(&self.surface, canonical, &self.source, builtin_defs),
            },
        }
    }
}

/// What a surface read is scoped to.
pub struct SurfaceScope<'a> {
    pub project: Option<&'a str>,
    pub milestone: Option<&'a str>,
    /// The storeys the viewer is showing; `None` reads every storey. Narrows
    /// which surfaces are served, never which rooms they are attributed
    /// against. See `entity_scope::StoreyScope`.
    pub storeys: Option<&'a entity_scope::StoreyScope>,
}

/// A surface read before it is named for its entity. See `openings::Assembled`,
/// which this mirrors: share everything except what would change a serde key.
pub struct Assembled {
    pub revision: String,
    pub phase_by_model: BTreeMap<String, BTreeMap<String, Option<String>>>,
    pub levels_by_model: BTreeMap<String, Vec<Level>>,
    pub surfaces: Vec<SurfaceResponse>,
}

/// The ceilings and floors use of `type_table::tabulate`: the one place a
/// surface's bag field and row field are named.
fn tabulate_surfaces(surfaces: &mut [SurfaceResponse]) -> Vec<Arc<PropertyMap>> {
    super::type_table::tabulate(surfaces, |s| (&mut s.surface.type_properties, &mut s.type_properties_ref))
}

/// The whole `/ceilings` body.
#[derive(Debug, Clone, Serialize)]
pub struct CeilingsResult {
    pub revision: String,
    pub phase_by_model: BTreeMap<String, BTreeMap<String, Option<String>>>,
    pub levels_by_model: BTreeMap<String, Vec<Level>>,
    pub ceilings: Vec<SurfaceResponse>,
    /// Each distinct type-property bag once; see `service::type_table`.
    pub type_property_sets: Vec<Arc<PropertyMap>>,
}

impl From<Assembled> for CeilingsResult {
    fn from(mut a: Assembled) -> Self {
        Self {
            type_property_sets: tabulate_surfaces(&mut a.surfaces),
            revision: a.revision,
            phase_by_model: a.phase_by_model,
            levels_by_model: a.levels_by_model,
            ceilings: a.surfaces,
        }
    }
}

/// The whole `/floors` body. A separate type from `CeilingsResult` for its one
/// differing key and nothing else.
#[derive(Debug, Clone, Serialize)]
pub struct FloorsResult {
    pub revision: String,
    pub phase_by_model: BTreeMap<String, BTreeMap<String, Option<String>>>,
    pub levels_by_model: BTreeMap<String, Vec<Level>>,
    pub floors: Vec<SurfaceResponse>,
    /// Each distinct type-property bag once; see `service::type_table`.
    pub type_property_sets: Vec<Arc<PropertyMap>>,
}

impl From<Assembled> for FloorsResult {
    fn from(mut a: Assembled) -> Self {
        Self {
            type_property_sets: tabulate_surfaces(&mut a.surfaces),
            revision: a.revision,
            phase_by_model: a.phase_by_model,
            levels_by_model: a.levels_by_model,
            floors: a.surfaces,
        }
    }
}

/// The whole `/walls` body: the ceilings body under its own key.
#[derive(Debug, Clone, Serialize)]
pub struct WallsResult {
    pub revision: String,
    pub phase_by_model: BTreeMap<String, BTreeMap<String, Option<String>>>,
    pub levels_by_model: BTreeMap<String, Vec<Level>>,
    pub walls: Vec<SurfaceResponse>,
    /// Each distinct type-property bag once; see `service::type_table`.
    pub type_property_sets: Vec<Arc<PropertyMap>>,
}

impl From<Assembled> for WallsResult {
    fn from(mut a: Assembled) -> Self {
        Self {
            type_property_sets: tabulate_surfaces(&mut a.surfaces),
            revision: a.revision,
            phase_by_model: a.phase_by_model,
            levels_by_model: a.levels_by_model,
            walls: a.surfaces,
        }
    }
}

/// The rooms a WALL bounds, as Revit named them in its own boundary segments (`Surface::bounds_rooms`).
///
/// **Authored, not measured**, which is the one place a wall's read departs from a slab's: a wall lies
/// alongside a room, never over it, so the overlap rule would find nothing. The three measurement fields
/// are 0.0 because nothing was measured, and a consumer that sorts on them gets the order Revit listed.
fn authored_rooms(surface: &Surface, model_id: &str) -> Vec<SurfaceRoom> {
    surface
        .bounds_rooms
        .iter()
        .map(|room_id| SurfaceRoom {
            room_id: room_id.clone(),
            model_id: model_id.to_string(),
            overlap_area: 0.0,
            fraction_of_element: 0.0,
            fraction_of_room: 0.0,
            mean_width: 0.0,
        })
        .collect()
}

/// Assemble a ceilings or floors read, or `None` when no snapshot of that kind
/// exists at all — the same "nothing pushed" signal every other entity returns.
pub fn assemble_surfaces<P: SurfacePayloadKind>(
    state: &AppState,
    scope: &SurfaceScope<'_>,
) -> Result<Option<Assembled>, ServiceError> {
    let kind = SurfaceKind::of::<P>();
    if !state.has_any_snapshot(kind.snapshot_kind()).map_err(ServiceError::Internal)? {
        return Ok(None);
    }

    // Phase 1 -- scope, through the same function every entity uses.
    let scoped: Vec<(ModelKey, P)> =
        entity_scope::scope_snapshots(state, kind.snapshot_kind(), scope.project, scope.milestone)?;

    let revision = entity_scope::revision(&scoped);
    let phase_by_model = entity_scope::phase_by_model(&scoped);
    let levels_by_model = entity_scope::levels_by_model(&scoped);
    // Resolved once per read, asked once per surface below.
    let storeys = scope.storeys.map(|s| s.admitter(&levels_by_model));
    let placement = super::placement::from_index(state)?;

    // Phase 2 -- the room candidates, once per project.
    //
    // `SameModel` always, never the project's `room_resolution` setting: that
    // setting exists to decide whether geometry may *override an absent
    // authored reference*, and a surface has no authored reference to be
    // absent. Reading it here would let a project switch this entity off
    // entirely and report every ceiling or floor as homeless, which is a wrong
    // answer rather than a disabled feature.
    //
    // The rooms are read once for every project in scope, and not at all when
    // no surface is.
    let registry = state.settings();
    let rooms = if scoped.is_empty() {
        None
    } else {
        Some(super::rooms::scope_payloads(state, &registry, scope.project, scope.milestone)?)
    };
    let mut candidates_by_project: BTreeMap<String, entity_scope::Candidates> = BTreeMap::new();
    for (_, payload) in &scoped {
        if candidates_by_project.contains_key(&payload.project().id) {
            continue;
        }
        let rooms = rooms.iter().flat_map(super::rooms::ScopedRooms::models);
        candidates_by_project.insert(
            payload.project().id.clone(),
            entity_scope::build_candidates(rooms, Some(&payload.project().id), RoomResolution::SameModel, &scoped),
        );
    }

    // Phase 2b -- the openings that are cut out of a wall's footprint.
    let openings = if kind == SurfaceKind::Walls {
        opening_footprints(state, scope)?
    } else {
        BTreeMap::new()
    };

    // Phase 3 -- derive.
    let mut surfaces: Vec<SurfaceResponse> = Vec::new();
    for (_key, payload) in &scoped {
        let project_id = &payload.project().id;
        let model = payload.model();
        let model_frame = placement.for_model(project_id, &model.id);
        let candidates = candidates_by_project.get(project_id);

        for surface in payload.surfaces() {
            // Before attribution, which is the expensive half of this read.
            if storeys.as_ref().is_some_and(|s| !s.admits(&model.id, &surface.level_id)) {
                continue;
            }
            // Attribution runs in the MODEL's own frame, before placement --
            // the room candidates were built in that frame too under
            // `SameModel`, so placing the surface first would compare a placed
            // surface against unplaced rooms and miss every time.
            //
            // The storey is found by the elevation the surface's OWN model
            // states for its own level id -- a `Level.id` is per document, so
            // the elevation is what crosses. A surface naming a level its model
            // does not declare is attributed to nothing rather than to every
            // room at every height.
            let rooms = if kind == SurfaceKind::Walls {
                authored_rooms(surface, &model.id)
            } else {
                candidates
                    .and_then(|c| {
                        let elevation = c.elevation_of(&model.id, &surface.level_id)?;
                        Some(attribute(surface, elevation, c.rooms_in_model(&model.id)))
                    })
                    .unwrap_or_default()
            };

            let mut surface = surface.clone();
            // A wall's pieces are the faces of its underside, which overlap and abut (one per layer or opening), so a
            // reader that drew them as they come would draw a seam across every door. Worked out here, in the model's
            // own frame, and never stored: the stored pieces stay what Revit said.
            //
            // **Doors and windows are cut out of it**: the plan shows the opening, not the wall that has one, so every
            // door and window footprint on the wall's own storey of its own model is subtracted. A wall is not told
            // which openings it hosts (no host id is exported), so this is geometry, and a footprint that only grazes
            // a wall removes only the part it covers.
            if kind == SurfaceKind::Walls {
                let cutters = openings
                    .get(&(project_id.clone(), model.id.clone(), surface.level_id.clone()))
                    .map_or(&[][..], Vec::as_slice);
                surface.polygons = footprint_without(&surface.polygons, cutters);
            }
            if let Some(transform) = model_frame {
                // Every piece, not just the first: placing one of them would put
                // the rest in the wrong frame.
                for piece in &mut surface.polygons {
                    super::placement::place_loops(transform, &mut piece.loops);
                }
            }
            surfaces.push(SurfaceResponse {
                surface,
                type_properties_ref: None,
                project_id: project_id.clone(),
                model_id: model.id.clone(),
                source: model.source.clone(),
                rooms,
            });
        }
    }

    Ok(Some(Assembled { revision, phase_by_model, levels_by_model, surfaces }))
}

/// Door and window footprints by (project, model, level id).
type OpeningFootprints = BTreeMap<(String, String, String), Vec<Polygon<f64>>>;

/// Every door and window footprint, by (project, model, level id): what a wall's plan outline has cut out of it.
///
/// An opening with no footprint (a family with no 3D geometry) cuts nothing. Read through the same scope as the walls,
/// so a milestone pins doors and windows exactly as it pins the walls beside them.
fn opening_footprints(state: &AppState, scope: &SurfaceScope<'_>) -> Result<OpeningFootprints, ServiceError> {
    let mut out = OpeningFootprints::new();
    let mut add = |project: &str, model: &str, openings: &[crate::contract::Opening]| {
        for opening in openings {
            let Some(outer) = opening.loops.first().filter(|l| l.points.len() >= 3) else {
                continue;
            };
            let ring = LineString::new(outer.points.iter().map(|p| Coord { x: p.x, y: p.y }).collect());
            out.entry((project.to_string(), model.to_string(), opening.level_id.clone()))
                .or_default()
                .push(Polygon::new(ring, vec![]));
        }
    };
    if state.has_any_snapshot(SnapshotKind::Doors).map_err(ServiceError::Internal)? {
        let doors: Vec<(ModelKey, crate::contract::DoorPayload)> =
            entity_scope::scope_snapshots(state, SnapshotKind::Doors, scope.project, scope.milestone)?;
        for (_, payload) in &doors {
            add(&payload.project.id, &payload.model.id, &payload.doors);
        }
    }
    if state.has_any_snapshot(SnapshotKind::Windows).map_err(ServiceError::Internal)? {
        let windows: Vec<(ModelKey, crate::contract::WindowPayload)> =
            entity_scope::scope_snapshots(state, SnapshotKind::Windows, scope.project, scope.milestone)?;
        for (_, payload) in &windows {
            add(&payload.project.id, &payload.model.id, &payload.windows);
        }
    }
    Ok(out)
}

/// The union of a surface's pieces with `cutters` subtracted, as pieces again: one per separate part, outer ring first,
/// holes after.
///
/// A piece that is not a usable ring (fewer than three points) is skipped, and a union that comes back empty returns the
/// pieces unchanged: a footprint drawn with seams is a better answer than none.
fn footprint_without(pieces: &[SurfacePolygon], cutters: &[Polygon<f64>]) -> Vec<SurfacePolygon> {
    let ring = |l: &Loop| LineString::new(l.points.iter().map(|p| Coord { x: p.x, y: p.y }).collect());
    let polys: Vec<Polygon<f64>> = pieces
        .iter()
        .filter_map(|piece| {
            let (outer, holes) = piece.loops.split_first()?;
            if outer.points.len() < 3 {
                return None;
            }
            Some(Polygon::new(
                ring(outer),
                holes.iter().filter(|h| h.points.len() >= 3).map(ring).collect(),
            ))
        })
        .collect();
    let Some((first, rest)) = polys.split_first() else {
        return pieces.to_vec();
    };
    let merged = rest.iter().fold(MultiPolygon::new(vec![first.clone()]), |acc, p| acc.union(p));
    let merged = cutters.iter().fold(merged, |acc, c| acc.difference(c));
    // The rings come back closed (first point repeated); the wire format's rings are open.
    let open = |ls: &LineString<f64>| {
        let mut points: Vec<Point2D> = ls.coords().map(|c| Point2D { x: c.x, y: c.y }).collect();
        if points.len() > 1 && points.first().zip(points.last()).is_some_and(|(a, b)| a.x == b.x && a.y == b.y) {
            points.pop();
        }
        Loop { points }
    };
    let out: Vec<SurfacePolygon> = merged
        .0
        .iter()
        .map(|p| SurfacePolygon { loops: std::iter::once(p.exterior()).chain(p.interiors()).map(open).collect() })
        .collect();
    if out.is_empty() {
        pieces.to_vec()
    } else {
        out
    }
}

/// Every surface attributed to one room, for the room-centric question these
/// entities were actually asked: "list ceilings by room", "list floors by room".
///
/// A thin inversion rather than a second assembly, so both answers are derived
/// from one attribution pass and cannot disagree.
pub fn by_room(surfaces: &[SurfaceResponse]) -> BTreeMap<RoomRef, Vec<&SurfaceResponse>> {
    let mut out: BTreeMap<RoomRef, Vec<&SurfaceResponse>> = BTreeMap::new();
    for response in surfaces {
        for room in &response.rooms {
            out.entry(RoomRef { model_id: room.model_id.clone(), room_id: room.room_id.clone() })
                .or_default()
                .push(response);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> SurfacePolygon {
        let p = |x, y| Point2D { x, y };
        SurfacePolygon { loops: vec![Loop { points: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)] }] }
    }

    #[test]
    fn pieces_that_abut_or_overlap_come_back_as_one_footprint() {
        // A wall either side of a door-sized overlap: two layers that overlap and one that only touches.
        let merged = footprint_without(
            &[
                rect(0.0, 0.0, 4.0, 1.0),
                rect(3.0, 0.0, 6.0, 1.0),
                rect(6.0, 0.0, 9.0, 1.0),
            ],
            &[],
        );
        assert_eq!(merged.len(), 1, "one part, not three pieces with seams between them");
        assert_eq!(merged[0].loops.len(), 1, "no holes");
        assert_eq!(merged[0].loops[0].points.len(), 4, "a rectangle, open ring");
    }

    #[test]
    fn separate_pieces_stay_separate_and_no_pieces_is_no_pieces() {
        assert_eq!(footprint_without(&[rect(0.0, 0.0, 1.0, 1.0), rect(5.0, 0.0, 6.0, 1.0)], &[]).len(), 2);
        assert!(footprint_without(&[], &[]).is_empty());
    }

    #[test]
    fn a_door_footprint_leaves_a_gap_in_the_wall() {
        let door = rect(4.0, -1.0, 6.0, 2.0);
        let cut = Polygon::new(
            LineString::new(door.loops[0].points.iter().map(|p| Coord { x: p.x, y: p.y }).collect()),
            vec![],
        );
        let parts = footprint_without(&[rect(0.0, 0.0, 10.0, 1.0)], &[cut]);
        assert_eq!(parts.len(), 2, "the wall is two pieces either side of the opening");
    }
}
