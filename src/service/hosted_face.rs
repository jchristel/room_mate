//! Items hung on a face of a ceiling or a floor: what they are, where, and whether a room has a face to hang them on.
//!
//! **Derived, never stored** (the rule for everything the server works out at read time): a blueprint already records, per item, the
//! family's placement type, the category of what hosts it and whether the host is a face (`Hosting`), and the instance's
//! `Elevation from Level`. A ceiling-hosted item is on the ceiling's UNDERSIDE and a floor-hosted one on its TOP, so no face
//! direction needs capturing for these two, and every blueprint captured since hosting was recorded answers. A wall's side
//! is not captured either, so a WALL face is the one that the plug-in finds from the room: the side of a wall that faces into it
//! (`FaceKind::Wall`).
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
    /// A side of a wall (a work plane family such as a shower head). Which side is not captured: the plug-in takes the wall
    /// face under the item's point that looks into the room, at the item's height.
    Wall,
    /// A level's own plane: a work plane family whose host is a Level (a tap, a floor box). Placed on that level's plane
    /// and nowhere else: there is no floor or ceiling to search for.
    Level,
}

/// The face an item is hung on and how high it is above the item's level, millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HostFace {
    pub kind: FaceKind,
    pub height_mm: f64,
}

/// The face a LINE based item lies on, by the same rule as a point item's: the kind from what hosts it, the height from
/// its curve (`LineEnds::height_mm`, above the room's level), since the family need not have `Elevation from Level`. A
/// floor face at a level's height is then that level's plane to the plug-in, as it is for any floor hosted item.
pub fn line_host_face_of(hosting: Option<&Hosting>, height_mm: Option<f64>) -> Option<HostFace> {
    let h = hosting?;
    if h.placement_type.as_deref() != Some("CurveBased") {
        return None;
    }
    // a level line only: a sloping or upright one has no height (`contract::ItemCurve`), on a wall as anywhere
    let kind = face_kind(h)?;
    Some(HostFace { kind, height_mm: height_mm.filter(|v| v.is_finite())? })
}

/// Which face the host is. A ceiling or a floor is a face of another element, so the host is a face; a level is a plane,
/// and the model says a work plane family on one is face hosted in some instances and not in others (the same family,
/// placed by hand or by a task).
fn face_kind(h: &Hosting) -> Option<FaceKind> {
    match (h.host_kind.as_deref()?.trim().to_ascii_lowercase().as_str(), h.face_hosted) {
        ("ceilings", true) => Some(FaceKind::Ceiling),
        ("floors", true) => Some(FaceKind::Floor),
        ("walls", true) => Some(FaceKind::Wall),
        ("levels", _) => Some(FaceKind::Level),
        _ => None,
    }
}

/// The face a work plane based item is hung on, `None` for anything else (a level based item, a wall, another family's face, an
/// older blueprint that did not record hosting, or an item with no readable height).
///
/// **The measured height wins over the property** (`contract::Item::height_mm`): a task's own face placed copy reads
/// `Elevation from Level` 0.0, so a blueprint captured from one would put a ceiling item on no ceiling. The property is
/// the fallback for a blueprint captured before the height was measured.
pub fn host_face_of(hosting: Option<&Hosting>, properties: &[Property], measured_mm: Option<f64>) -> Option<HostFace> {
    let h = hosting?;
    if h.placement_type.as_deref() != Some("WorkPlaneBased") {
        return None;
    }
    let kind = face_kind(h)?;
    let height_mm = measured_mm
        .or_else(|| {
            properties
                .iter()
                .find(|p| p.name == HEIGHT_PROPERTY)
                .and_then(|p| p.value.trim().parse::<f64>().ok())
        })
        .filter(|v| v.is_finite())?;
    Some(HostFace { kind, height_mm })
}

/// Why a task does not place an item, from how it was hosted when captured: the kinds of host that no rule places yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotPlaced {
    /// A family placed between two levels.
    TwoLevelsBased,
    /// A line based family (it has a location curve, not a point).
    LineBased,
    /// A work plane family on the face of another family (a mixer on a wall finish).
    OtherFamilyFace,
    /// A work plane family on a roof.
    Roof,
    /// A work plane family on stairs.
    Stairs,
    /// A work plane family on a ceiling or a floor whose height the blueprint did not record readably.
    NoHeight,
    /// A work plane family the model says nothing hosts.
    NoHost,
    /// A host based family (it needs a wall, or any other element, to host it: a wall bracket, a ceiling fan). Only FACE based
    /// families are placed, whatever their face belongs to.
    HostBased,
    /// Any other placement type of family.
    OtherPlacement,
}

/// An item no task places, and why, in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unplaced {
    pub kind: NotPlaced,
    pub why: String,
}

impl NotPlaced {
    fn why(self) -> &'static str {
        match self {
            NotPlaced::TwoLevelsBased => "it is placed between two levels, which a task does not place yet",
            NotPlaced::LineBased => {
                "it is a line based family on no floor, ceiling, wall or level, which a task does not place"
            }
            NotPlaced::OtherFamilyFace => {
                "it hangs on the face of another family (a wall finish, say), which a task does not place"
            }
            NotPlaced::Roof => "it hangs on a roof, which a task does not place",
            NotPlaced::Stairs => "it hangs on stairs, which a task does not place",
            NotPlaced::NoHeight => "it hangs on a ceiling, floor or wall but the blueprint does not record its height",
            NotPlaced::NoHost => "the model says nothing hosts it, so a task has nothing to place it on",
            NotPlaced::HostBased => {
                "it is a family that needs a wall or ceiling to host it, and a task places only face based families"
            }
            NotPlaced::OtherPlacement => "its family is placed in a way a task does not know",
        }
    }
}

/// Whether a task places an item as it was hosted when captured, `None` when it does, else why not. **`None` also for a blueprint
/// that recorded no hosting**: that cannot be told, which is not a reason, and the plug-in decides from the family.
///
/// The one place that knows, so the viewer can show which items a task leaves out and the plug-in can say why it did.
pub fn unplaced(hosting: Option<&Hosting>, properties: &[Property], measured_mm: Option<f64>) -> Option<Unplaced> {
    let h = hosting?;
    let placement = h.placement_type.as_deref()?;
    let host = h.host_kind.as_deref().map(|k| k.trim().to_ascii_lowercase());
    let kind = match placement {
        "OneLevelBased" => return None,
        "TwoLevelsBased" => NotPlaced::TwoLevelsBased,
        // A level line is placed on a floor, a ceiling, a wall or a level at its height; any other line is not placed.
        "CurveBased" => {
            if line_host_face_of(hosting, measured_mm).is_some() {
                return None;
            }
            if face_kind(h).is_some() {
                NotPlaced::NoHeight
            } else {
                NotPlaced::LineBased
            }
        }
        "OneLevelBasedHosted" => NotPlaced::HostBased,
        "WorkPlaneBased" => {
            if host_face_of(hosting, properties, measured_mm).is_some() {
                return None;
            }
            match host.as_deref() {
                None => NotPlaced::NoHost,
                Some("roofs") => NotPlaced::Roof,
                Some("stairs") => NotPlaced::Stairs,
                Some("ceilings" | "floors" | "levels" | "walls") => NotPlaced::NoHeight,
                Some(_) => NotPlaced::OtherFamilyFace,
            }
        }
        _ => NotPlaced::OtherPlacement,
    };
    Some(Unplaced { kind, why: kind.why().to_string() })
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
    fn test_the_measured_height_wins_over_a_property_that_reads_zero() {
        let ceiling = hosting("WorkPlaneBased", "Ceilings", true);
        let found = host_face_of(Some(&ceiling), &height("0.0"), Some(2700.0)).unwrap();
        assert_eq!(2700.0, found.height_mm);
    }

    #[test]
    fn test_a_line_on_a_floor_with_a_height_is_placed_and_without_one_says_so() {
        let floor = hosting("CurveBased", "Floors", true);
        assert_eq!(None, unplaced(Some(&floor), &[], Some(0.0)));
        assert_eq!(Some(NotPlaced::NoHeight), unplaced(Some(&floor), &[], None).map(|u| u.kind));
    }

    #[test]
    fn test_a_line_on_a_face_takes_its_kind_from_the_host_and_its_height_from_the_curve() {
        let floor = hosting("CurveBased", "Floors", true);
        let found = line_host_face_of(Some(&floor), Some(0.0)).unwrap();
        assert_eq!((found.kind, found.height_mm), (FaceKind::Floor, 0.0));
        assert_eq!(
            None,
            line_host_face_of(Some(&floor), None),
            "a sloping line, or one with no height, lies on no face"
        );
        let wall = line_host_face_of(Some(&hosting("CurveBased", "Walls", true)), Some(900.0)).unwrap();
        assert_eq!((wall.kind, wall.height_mm), (FaceKind::Wall, 900.0));
        assert_eq!(
            None,
            line_host_face_of(Some(&hosting("CurveBased", "Walls", false)), Some(900.0)),
            "not a face"
        );
        assert_eq!(None, line_host_face_of(Some(&hosting("WorkPlaneBased", "Floors", true)), Some(0.0)));
    }

    #[test]
    fn test_a_ceiling_or_floor_face_with_a_height_is_derived_from_what_the_blueprint_already_says() {
        let c = host_face_of(Some(&hosting("WorkPlaneBased", "Ceilings", true)), &height("2700.0"), None).unwrap();
        assert_eq!((c.kind, c.height_mm), (FaceKind::Ceiling, 2700.0));
        let f = host_face_of(Some(&hosting("WorkPlaneBased", " Floors ", true)), &height("0"), None).unwrap();
        assert_eq!((f.kind, f.height_mm), (FaceKind::Floor, 0.0));
        // a side of a wall, at a height
        let w = host_face_of(Some(&hosting("WorkPlaneBased", "Walls", true)), &height("1100"), None).unwrap();
        assert_eq!((w.kind, w.height_mm), (FaceKind::Wall, 1100.0));
        assert_eq!(
            None,
            host_face_of(Some(&hosting("WorkPlaneBased", "Walls", false)), &height("1100"), None)
        );
        // a level's plane, whether or not the model calls it face hosted
        for face in [false, true] {
            let l = host_face_of(Some(&hosting("WorkPlaneBased", "Levels", face)), &height("0.0"), None).unwrap();
            assert_eq!((l.kind, l.height_mm), (FaceKind::Level, 0.0), "face {face}");
        }
    }

    #[test]
    fn test_nothing_else_is_a_ceiling_or_floor_face() {
        let h = height("2700");
        for (placement, host, face) in [
            ("OneLevelBased", "Levels", false),
            ("WorkPlaneBased", "Generic Models", true),
            ("OneLevelBased", "Ceilings", true),
            ("WorkPlaneBased", "Ceilings", false),
        ] {
            assert_eq!(
                None,
                host_face_of(Some(&hosting(placement, host, face)), &h, None),
                "{placement} {host} {face}"
            );
        }
        // an older blueprint that recorded no hosting cannot be told
        assert_eq!(None, host_face_of(None, &h, None));
    }

    #[test]
    fn test_what_a_task_places_and_what_it_leaves_out_with_the_reason() {
        let h = height("0.0");
        let why = |p: &str, host: Option<&str>, face: bool| {
            let hosting = Hosting {
                placement_type: Some(p.to_string()),
                host_kind: host.map(str::to_string),
                face_hosted: face,
            };
            unplaced(Some(&hosting), &h, None).map(|u| u.kind)
        };
        for (p, host, face) in [
            ("OneLevelBased", None, false),
            ("WorkPlaneBased", Some("Ceilings"), true),
            ("WorkPlaneBased", Some("Floors"), true),
            ("WorkPlaneBased", Some("Levels"), false),
            ("WorkPlaneBased", Some("Levels"), true),
        ] {
            assert_eq!(None, why(p, host, face), "{p} {host:?} {face}");
        }
        assert_eq!(Some(NotPlaced::TwoLevelsBased), why("TwoLevelsBased", None, false));
        assert_eq!(Some(NotPlaced::LineBased), why("CurveBased", None, false));
        for host in [Some("Walls"), Some("Ceilings"), None] {
            assert_eq!(Some(NotPlaced::HostBased), why("OneLevelBasedHosted", host, false), "{host:?}");
        }
        assert_eq!(Some(NotPlaced::OtherFamilyFace), why("WorkPlaneBased", Some("Generic Models"), true));
        assert_eq!(Some(NotPlaced::OtherFamilyFace), why("WorkPlaneBased", Some("Casework"), true));
        assert_eq!(Some(NotPlaced::Roof), why("WorkPlaneBased", Some("Roofs"), true));
        assert_eq!(Some(NotPlaced::Stairs), why("WorkPlaneBased", Some("Stairs"), true));
        // a wall's face is placed at its height (the case above gives one); with none it is its own reason
        assert_eq!(None, why("WorkPlaneBased", Some("Walls"), true));
        let wall = Hosting {
            placement_type: Some("WorkPlaneBased".into()),
            host_kind: Some("Walls".into()),
            face_hosted: true,
        };
        assert_eq!(Some(NotPlaced::NoHeight), unplaced(Some(&wall), &[], None).map(|u| u.kind));
        assert_eq!(Some(NotPlaced::NoHost), why("WorkPlaneBased", None, false));
        assert_eq!(Some(NotPlaced::OtherPlacement), why("Adaptive", None, false));
        // a face of a ceiling with no readable height is its own reason, never "another family"
        let ceiling = Hosting {
            placement_type: Some("WorkPlaneBased".into()),
            host_kind: Some("Ceilings".into()),
            face_hosted: true,
        };
        assert_eq!(Some(NotPlaced::NoHeight), unplaced(Some(&ceiling), &[], None).map(|u| u.kind));
        // no hosting recorded, or no placement type: cannot be told, so not a reason
        assert_eq!(None, unplaced(None, &h, None));
        assert_eq!(None, unplaced(Some(&Hosting::default()), &h, None));
    }

    #[test]
    fn test_an_unreadable_or_missing_height_is_no_face_and_never_zero() {
        let ceiling = hosting("WorkPlaneBased", "Ceilings", true);
        for v in ["", "None", "no Value", "Exception: x", "NaN"] {
            assert_eq!(None, host_face_of(Some(&ceiling), &height(v), None), "{v:?}");
        }
        assert_eq!(None, host_face_of(Some(&ceiling), &[], None));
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
