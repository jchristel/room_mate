//! A wall's plan footprint, worked out at read time: the union of its pieces with the doors and windows cut out.
//!
//! A wall's stored pieces are the faces of its underside, which overlap and abut (one per layer or opening), so a reader
//! that drew them as they come would draw a seam across every opening. The plan shows the opening, not the wall that has
//! one, so every door and window footprint on the wall's own storey of its own model is subtracted. A wall is not told which
//! openings it hosts (no host id is exported), so this is geometry. **Never stored**: the stored pieces stay what Revit said.
//! Split from `surfaces` when it passed the ~500-line trigger; it has one caller there.

use std::collections::BTreeMap;

use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon};

use crate::contract::{Loop, Point2D, SurfacePolygon};
use crate::state::AppState;
use crate::storage::SnapshotKind;

use super::surfaces::SurfaceScope;
use super::{entity_scope, ServiceError};

/// Door and window footprints by (project, model, level id).
pub(super) type OpeningFootprints = BTreeMap<(String, String, String), Vec<Polygon<f64>>>;

/// Every door and window footprint, by (project, model, level id): what a wall's plan outline has cut out of it.
///
/// An opening with no footprint (a family with no 3D geometry) cuts nothing. Read through the same scope as the walls,
/// so a milestone pins doors and windows exactly as it pins the walls beside them.
pub(super) fn opening_footprints(
    state: &AppState,
    scope: &SurfaceScope<'_>,
) -> Result<OpeningFootprints, ServiceError> {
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
        let doors: Vec<(crate::state::ModelKey, crate::contract::DoorPayload)> =
            entity_scope::scope_snapshots(state, SnapshotKind::Doors, scope.project, scope.milestone)?;
        for (_, payload) in &doors {
            add(&payload.project.id, &payload.model.id, &payload.doors);
        }
    }
    if state.has_any_snapshot(SnapshotKind::Windows).map_err(ServiceError::Internal)? {
        let windows: Vec<(crate::state::ModelKey, crate::contract::WindowPayload)> =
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
pub(super) fn footprint_without(pieces: &[SurfacePolygon], cutters: &[Polygon<f64>]) -> Vec<SurfacePolygon> {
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
