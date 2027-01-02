//! The template's elevation markers and views put into another room: wall to wall when the shapes pair,
//! by side of a rectangle when they do not.

use super::*;
use crate::service::blueprint_geometry::{coarse_outline, dot, edges, inside, rotate, sub, Edge, Pt};
use crate::service::elevation_facing::{read_sheet, Elevation, Marker};
use crate::service::rls_turn::{is_square, main_directions, view_turn, wall_pairing};
use serde_json::Value;

/// A point as `(along, off)` in an edge's frame: along it from `a`, and into the room.
pub(super) fn in_frame(p: Pt, e: &Edge) -> Pt {
    let d = sub(p, e.a);
    (dot(d, e.t), dot(d, e.n))
}

/// Components `(t, n)` of a vector in an edge's frame.
pub(super) fn comps(v: Pt, e: &Edge) -> Pt {
    (dot(v, e.t), dot(v, e.n))
}

pub(super) fn from_comps(c: Pt, e: &Edge) -> Pt {
    (e.t.0 * c.0 + e.n.0 * c.1, e.t.1 * c.0 + e.n.1 * c.1)
}

/// Put every elevation of `sheet` (made for `template`) into `target`. Both rings are the FINE
/// outline, counter-clockwise, in their own model's frame; the coarse outline is taken here.
/// Returns what could be placed and a message for what could not.
pub fn transfer(sheet: &Value, template: &[Pt], target: &[Pt], request: &RlsRequest) -> (Vec<MarkerPlan>, Vec<String>) {
    let (tc, gc) = (coarse_outline(template), coarse_outline(target));
    let mut notes = Vec::new();
    let (sheet_markers, elevations) = read_sheet(sheet, &tc);
    if elevations.is_empty() {
        return (Vec::new(), notes);
    }
    // outlines with no corners to pair fall through to the sides of the rooms too
    if tc.len() != gc.len() || tc.len() < 3 {
        notes.push(format!(
            "the elevations were placed by side of the room, not wall by wall (the template room has {} walls and this room {}): check them",
            tc.len(),
            gc.len()
        ));
        return (by_side(&sheet_markers, &elevations, template, target, request), notes);
    }
    let shift = wall_pairing(&tc, &gc, is_square(target)).map_or(0, |p| p.0);
    let (te, ge) = (edges(&tc), edges(&gc));

    // The views that can be placed, with the wall each faces.
    let mut placeable: Vec<(&Elevation, usize, i64, i64)> = Vec::new();
    for ev in &elevations {
        let (Some(marker_id), Some(index)) = (ev.marker_id, ev.marker_index) else {
            notes.push(format!("view {}: it has no marker in the sheet, so it was not placed", ev.view_id));
            continue;
        };
        match &ev.wall {
            Some(face) if ev.line_start.is_some() && ev.line_end.is_some() && ev.looks.is_some() => {
                placeable.push((ev, face.edge, marker_id, index));
            }
            _ => notes.push(format!(
                "view {}: it faces no wall of the template room, so it was not placed{}",
                ev.view_id,
                if ev.findings.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", ev.findings.join("; "))
                }
            )),
        }
    }

    let mut markers: Vec<MarkerPlan> = Vec::new();
    // Each marker is placed once, from its lowest-numbered view, so its views share one point.
    let mut ids: Vec<i64> = placeable.iter().map(|p| p.2).collect();
    ids.sort_unstable();
    ids.dedup();
    for marker_id in ids {
        let mut views: Vec<&(&Elevation, usize, i64, i64)> = placeable.iter().filter(|p| p.2 == marker_id).collect();
        views.sort_by_key(|p| p.3);
        let (first, first_edge, ..) = *views[0];
        let m = sheet_markers
            .iter()
            .find(|sm| sm.marker_id == marker_id)
            .and_then(|sm| sm.location)
            .map_or_else(
                || marker_from_view_axes(&views.iter().map(|p| p.0).collect::<Vec<_>>(), first),
                |l| (l[0], l[1]),
            );
        let t_edge = &te[first_edge];
        let g_edge = &ge[(first_edge + shift) % ge.len()];
        let (along, off) = in_frame(m, t_edge);
        let along_target = if t_edge.len > 0.0 { along / t_edge.len * g_edge.len } else { along };
        let location = g_edge.point(along_target, off);

        let mut plans = Vec::new();
        for &&(ev, edge, _, index) in &views {
            let (t_e, g_i) = (&te[edge], (edge + shift) % ge.len());
            let g_e = &ge[g_i];
            let (Some(s), Some(e), Some(l)) = (ev.line_start, ev.line_end, ev.looks) else {
                continue;
            };
            let from_m = |p: Pt| from_comps(comps(sub(p, m), t_e), g_e);
            let (ds, de) = (from_m((s[0], s[1])), from_m((e[0], e[1])));
            let looks = from_comps(comps((l[0], l[1]), t_e), g_e);
            let line_start = (location.0 + ds.0, location.1 + ds.1);
            let line_end = (location.0 + de.0, location.1 + de.1);
            let mid = ((line_start.0 + line_end.0) / 2.0, (line_start.1 + line_end.1) / 2.0);
            // Distance from the line to the faced wall, along the way the view looks.
            let toward = -dot(looks, g_e.n);
            let to_wall = (toward > 0.1).then(|| dot(sub(mid, g_e.a), g_e.n) / toward).filter(|d| *d >= 0.0);
            let mut depth = ev.depth_mm.unwrap_or_else(|| to_wall.unwrap_or(0.0));
            if let Some(o) = request.depths.iter().find(|o| o.view_id == ev.view_id) {
                match (o.depth_mm, o.to_wall, to_wall) {
                    (Some(d), _, _) if d > 0.0 => depth = d,
                    (_, true, Some(w)) => depth = w,
                    (_, true, None) => {
                        notes.push(format!("view {}: it meets its wall too obliquely to look as far as it", ev.view_id))
                    }
                    _ => {}
                }
            }
            plans.push(ViewPlan {
                view_id: ev.view_id,
                marker_index: index,
                line_start: [line_start.0, line_start.1],
                line_end: [line_end.0, line_end.1],
                looks: [looks.0, looks.1],
                depth_mm: depth,
                depth_to_wall_mm: to_wall,
                faces_edge: g_i,
            });
        }
        markers.push(MarkerPlan { marker_id, location: [location.0, location.1], views: plans });
    }
    (markers, notes)
}

/// How far past the wall a view placed by side looks, so the wall itself is drawn.
pub(super) const BY_SIDE_PAST_WALL_MM: f64 = 100.0;

/// The rectangle round `ring` lying at `deg`, counter-clockwise from its bottom left corner in the turned axes.
pub(super) fn rectangle_at(ring: &[Pt], deg: f64) -> Option<Vec<Pt>> {
    let seen: Vec<Pt> = ring.iter().map(|&p| rotate(p, -deg)).collect();
    let (lo, hi) = bounds(&seen)?;
    Some(
        [(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])]
            .iter()
            .map(|&p| rotate(p, deg))
            .collect(),
    )
}

/// `p` when it is inside `ring`, else the point of a coarse grid over the room furthest from its boundary: an L shaped
/// room's rectangle has a corner that is not the room.
pub(super) fn inside_room(p: Pt, ring: &[Pt]) -> Pt {
    if inside(p, ring, 1.0) {
        return p;
    }
    let Some((lo, hi)) = bounds(ring) else { return p };
    let clear = |q: Pt| {
        edges(ring)
            .iter()
            .map(|e| {
                let along = dot(sub(q, e.a), e.t).clamp(0.0, e.len);
                let d = sub(q, e.point(along, 0.0));
                d.0.hypot(d.1)
            })
            .fold(f64::INFINITY, f64::min)
    };
    (1..40)
        .flat_map(|i| (1..40).map(move |j| (f64::from(i) / 40.0, f64::from(j) / 40.0)))
        .map(|(u, v)| (lo[0] + u * (hi[0] - lo[0]), lo[1] + v * (hi[1] - lo[1])))
        .filter(|&q| inside(q, ring, 0.0))
        .max_by(|&a, &b| clear(a).total_cmp(&clear(b)))
        .unwrap_or(p)
}

/// The elevations of a room whose walls cannot be paired one to one with the template's: both rooms are taken as the
/// rectangle round them (the target's turned as its plan is), each template view goes to the side it looks at, its
/// marker keeps its place in proportion, it is as wide as the side plus what the template's view overhung its own, and
/// it looks as far as the side.
pub(super) fn by_side(
    sheet_markers: &[Marker],
    elevations: &[Elevation],
    template: &[Pt],
    target: &[Pt],
    request: &RlsRequest,
) -> Vec<MarkerPlan> {
    let main = main_directions(&[template]).first().map_or(0.0, |d| d.deg);
    let turn = view_turn(template, target).map_or(0.0, |t| t.angle_deg);
    let (Some(tr), Some(gr)) = (rectangle_at(template, main), rectangle_at(target, main + turn)) else {
        return Vec::new();
    };
    let (te, ge) = (edges(&tr), edges(&gr));
    let mut ids: Vec<i64> = elevations.iter().filter_map(|e| e.marker_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut markers = Vec::new();
    for marker_id in ids {
        let mut views: Vec<&Elevation> = elevations
            .iter()
            .filter(|e| e.marker_id == Some(marker_id) && e.marker_index.is_some())
            .filter(|e| e.line_start.is_some() && e.line_end.is_some() && e.looks.is_some())
            .collect();
        views.sort_by_key(|e| e.marker_index);
        let Some(&first) = views.first() else { continue };
        let m = sheet_markers
            .iter()
            .find(|sm| sm.marker_id == marker_id)
            .and_then(|sm| sm.location)
            .map_or_else(|| marker_from_view_axes(&views, first), |l| (l[0], l[1]));
        // the marker's place in the template's rectangle, as shares of its two sides
        let (along, off) = in_frame(m, &te[0]);
        let location = inside_room(ge[0].point(along / te[0].len * ge[0].len, off / te[1].len * ge[1].len), target);

        let mut plans = Vec::new();
        for ev in views {
            let (Some(s), Some(e), Some(l)) = (ev.line_start, ev.line_end, ev.looks) else {
                continue;
            };
            // the side looked at: the one whose inward normal points back at the viewer
            let Some(i) = (0..4).min_by(|&a, &b| dot(te[a].n, (l[0], l[1])).total_cmp(&dot(te[b].n, (l[0], l[1]))))
            else {
                continue;
            };
            let (t_e, g_e) = (&te[i], &ge[i]);
            let (sx, ex) = (in_frame((s[0], s[1]), t_e).0, in_frame((e[0], e[1]), t_e).0);
            let over = (((ex - sx).abs() - t_e.len) / 2.0).max(0.0);
            let line_mid = ((s[0] + e[0]) / 2.0, (s[1] + e[1]) / 2.0);
            let stand = dot(sub(line_mid, m), (-t_e.n.0, -t_e.n.1));
            let to_wall = (in_frame(location, g_e).1 - stand).max(BY_SIDE_PAST_WALL_MM);
            let (a, b) = (g_e.point(-over, to_wall), g_e.point(g_e.len + over, to_wall));
            let (line_start, line_end) = if ex >= sx { (a, b) } else { (b, a) };
            let mut depth = to_wall + BY_SIDE_PAST_WALL_MM;
            if let Some(o) = request.depths.iter().find(|o| o.view_id == ev.view_id) {
                match o.depth_mm {
                    Some(d) if d > 0.0 => depth = d,
                    _ if o.to_wall => depth = to_wall,
                    _ => {}
                }
            }
            plans.push(ViewPlan {
                view_id: ev.view_id,
                marker_index: ev.marker_index.unwrap_or_default(),
                line_start: [line_start.0, line_start.1],
                line_end: [line_end.0, line_end.1],
                looks: [-g_e.n.0, -g_e.n.1],
                depth_mm: depth,
                depth_to_wall_mm: Some(to_wall),
                faces_edge: i,
            });
        }
        markers.push(MarkerPlan { marker_id, location: [location.0, location.1], views: plans });
    }
    markers
}

/// Where a marker whose own point was not exported must be: on the axis of every view it carries (the line
/// through the middle of the elevation line, along the way the view looks), so the point nearest all the
/// axes in the least-squares sense. Views at different angles pin it down (a four-view marker exactly, however
/// far each line was dragged from the marker); with only parallel axes (one view, or two facing each other)
/// the position along them is unknown and the middle of the first view's line stands in.
pub(super) fn marker_from_view_axes(views: &[&Elevation], first: &Elevation) -> Pt {
    let (mut a, mut b, mut d) = (0.0, 0.0, 0.0); // normal matrix [[a, b], [b, d]]
    let (mut rx, mut ry) = (0.0, 0.0);
    for ev in views {
        let Some(l) = ev.looks else { continue };
        let len = l[0].hypot(l[1]);
        if len == 0.0 {
            continue;
        }
        // n: unit normal to the axis; the axis passes through the middle of the line
        let n = (-l[1] / len, l[0] / len);
        let m = ev.line_midpoint();
        a += n.0 * n.0;
        b += n.0 * n.1;
        d += n.1 * n.1;
        let k = n.0 * m.0 + n.1 * m.1;
        rx += n.0 * k;
        ry += n.1 * k;
    }
    let det = a * d - b * b;
    if det.abs() < 1e-6 {
        return first.line_midpoint();
    }
    ((d * rx - b * ry) / det, (a * ry - b * rx) / det)
}

impl Elevation {
    /// The middle of the elevation line, for a marker whose own point was not exported. A view
    /// with no line was not placeable before this is asked.
    fn line_midpoint(&self) -> Pt {
        match (self.line_start, self.line_end) {
            (Some(s), Some(e)) => ((s[0] + e[0]) / 2.0, (s[1] + e[1]) / 2.0),
            _ => (0.0, 0.0),
        }
    }
}
