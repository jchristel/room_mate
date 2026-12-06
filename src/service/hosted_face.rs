//! Items hung on a face of a ceiling or a floor: what they are, where, and whether a room has a face to hang them on.
//!
//! **Derived, never stored** (the rule for everything the server works out at read time): a blueprint already records, per item, the
//! family's placement type, the category of what hosts it and whether the host is a face (`Hosting`), and the instance's
//! `Elevation from Level`. A ceiling-hosted item is on the ceiling's UNDERSIDE and a floor-hosted one on its TOP, so no face
//! direction needs capturing for these two, and every blueprint captured since hosting was recorded answers. A wall's side
//! cannot be read from its category, so a wall hosted item is not derived here.
//!
//! **A ceiling item follows an exact height.** Measured in Revit 2026 (`scripts/fixtures/room-hosted-faces-probe.json`): a search for
//! the nearest ceiling or floor face by height alone put a ceiling item on a floor 2967 mm below, so a ceiling item goes only on a
//! ceiling at its recorded height and a room with none is a finding, not a placement somewhere else. The height is compared to the
//! room's own ceilings (`Surface::height_offset`, to the underside, above the level); a ceiling over the room is on its storey by
//! construction (`surface_attribution::attribute`), so the two heights are above the same level.

use serde::{Deserialize, Serialize};

use super::blueprint_capture::FT_TO_MM;
use super::blueprint_model::{Hosting, Property};
use super::room_locator::RoomRef;
use super::surfaces::{assemble_surfaces, SurfaceScope};
use super::ServiceError;
use crate::contract::CeilingPayload;
use crate::state::AppState;

/// How far apart two heights may be and still be the same ceiling: Revit's own rounding, not a leniency.
pub const HEIGHT_TOLERANCE_MM: f64 = 1.0;

/// How much of a room a ceiling must cover to be the room's ceiling and not a graze. Measured on House A's 30 ceilings: the grazes
/// cover 0.1% to 0.3% of the room (a 3022 mm ceiling over 0.1% of one room), and the smallest real one 11%.
pub const MIN_ROOM_COVERAGE: f64 = 0.05;

/// The instance parameter that says how high above its level an item is: for an item on a face, the face's height.
const HEIGHT_PROPERTY: &str = "Elevation from Level";

/// Which face an item is hung on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceKind {
    /// The underside of a ceiling.
    Ceiling,
    /// The top of a floor. A floor face at a level's height is a level's plane to a plug-in, and is placed there.
    Floor,
}

/// The face an item is hung on and how high it is above the item's level, millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HostFace {
    pub kind: FaceKind,
    pub height_mm: f64,
}

/// The face a work plane based item is hung on, `None` for anything else (a level based item, a wall, another family's face, an
/// older blueprint that did not record hosting, or an item with no readable height).
pub fn host_face_of(hosting: Option<&Hosting>, properties: &[Property]) -> Option<HostFace> {
    let h = hosting?;
    if h.placement_type.as_deref() != Some("WorkPlaneBased") || !h.face_hosted {
        return None;
    }
    let kind = match h.host_kind.as_deref()?.trim().to_ascii_lowercase().as_str() {
        "ceilings" => FaceKind::Ceiling,
        "floors" => FaceKind::Floor,
        _ => return None,
    };
    let height_mm = properties
        .iter()
        .find(|p| p.name == HEIGHT_PROPERTY)
        .and_then(|p| p.value.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())?;
    Some(HostFace { kind, height_mm })
}

/// The heights (mm above the level, to the underside) of the ceilings over a room, sorted and without repeats; `None` when the
/// project has no ceilings pushed at all, which is "cannot say", not "none".
pub fn room_ceiling_heights(state: &AppState, project: &str, room: &RoomRef) -> Result<Option<Vec<f64>>, ServiceError> {
    let scope = SurfaceScope { project: Some(project), milestone: None, storeys: None };
    let Some(assembled) = assemble_surfaces::<CeilingPayload>(state, &scope)? else {
        return Ok(None);
    };
    let mut heights: Vec<f64> = assembled
        .surfaces
        .iter()
        .filter(|s| {
            s.rooms.iter().any(|r| {
                r.model_id == room.model_id && r.room_id == room.room_id && r.fraction_of_room >= MIN_ROOM_COVERAGE
            })
        })
        .filter_map(|s| s.surface.height_offset)
        .map(|ft| ft * FT_TO_MM)
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() <= HEIGHT_TOLERANCE_MM);
    Ok(Some(heights))
}

/// Whether one of a room's ceilings is at a height.
pub fn has_ceiling_at(heights: &[f64], height_mm: f64) -> bool {
    heights.iter().any(|h| (h - height_mm).abs() <= HEIGHT_TOLERANCE_MM)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosting(placement: &str, host: &str, face: bool) -> Hosting {
        Hosting {
            placement_type: Some(placement.to_string()),
            host_kind: Some(host.to_string()),
            face_hosted: face,
        }
    }

    fn height(v: &str) -> Vec<Property> {
        vec![Property { name: "Elevation from Level".to_string(), value: v.to_string() }]
    }

    #[test]
    fn test_a_ceiling_or_floor_face_with_a_height_is_derived_from_what_the_blueprint_already_says() {
        let c = host_face_of(Some(&hosting("WorkPlaneBased", "Ceilings", true)), &height("2700.0")).unwrap();
        assert_eq!((c.kind, c.height_mm), (FaceKind::Ceiling, 2700.0));
        let f = host_face_of(Some(&hosting("WorkPlaneBased", " Floors ", true)), &height("0")).unwrap();
        assert_eq!((f.kind, f.height_mm), (FaceKind::Floor, 0.0));
    }

    #[test]
    fn test_nothing_else_is_a_ceiling_or_floor_face() {
        let h = height("2700");
        for (placement, host, face) in [
            ("WorkPlaneBased", "Levels", false),
            ("WorkPlaneBased", "Walls", true),
            ("WorkPlaneBased", "Generic Models", true),
            ("OneLevelBased", "Ceilings", true),
            ("WorkPlaneBased", "Ceilings", false),
        ] {
            assert_eq!(None, host_face_of(Some(&hosting(placement, host, face)), &h), "{placement} {host} {face}");
        }
        // an older blueprint that recorded no hosting cannot be told
        assert_eq!(None, host_face_of(None, &h));
    }

    #[test]
    fn test_an_unreadable_or_missing_height_is_no_face_and_never_zero() {
        let ceiling = hosting("WorkPlaneBased", "Ceilings", true);
        for v in ["", "None", "no Value", "Exception: x", "NaN"] {
            assert_eq!(None, host_face_of(Some(&ceiling), &height(v)), "{v:?}");
        }
        assert_eq!(None, host_face_of(Some(&ceiling), &[]));
    }

    #[test]
    fn test_a_ceiling_is_at_a_height_only_when_it_is_that_height_and_not_the_nearest() {
        let heights = [2400.0, 2700.0];
        assert!(has_ceiling_at(&heights, 2700.0));
        assert!(has_ceiling_at(&heights, 2700.6));
        // 2850 is 150 mm from a ceiling and has none: the probe put such an item 2967 mm away when it took the nearest
        assert!(!has_ceiling_at(&heights, 2850.0));
        assert!(!has_ceiling_at(&[], 2700.0));
    }
}
