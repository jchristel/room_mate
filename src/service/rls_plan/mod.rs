//! What a create-RLS task tells Revit beyond "copy this sheet": the sheet size, and where each
//! elevation marker and its views go in THIS room (`docs`: the RLS methodology tab).
//!
//! **The template sheet is the source and the room is the target.** A library sheet was made for
//! one room and carries, per elevation viewport, the marker, the view's index on it, the
//! elevation line, the direction and the depth (duHast `DataViewElevation`). Making the same
//! sheet for another room needs those put into that room, which is what this does.
//!
//! **Transfer is by the walls, never by coordinates.** Both rooms are read at the coarse outline
//! (the jogs under 350 mm taken out, as blueprints are), the template's wall that an elevation
//! faces (`elevation_facing`) is mapped to the target's by the cyclic shift that fits the shapes
//! (`rls_turn::wall_pairing`: no reflection, and of the shifts shape cannot tell apart, the one the plan is turned
//! by, so the plan and the elevations agree on which wall is which), and then:
//! - the marker keeps its **fraction along** the wall and its **distance from** the wall,
//! - each view's line ends and direction keep their offsets from the marker, measured in the
//!   frame of the wall that view faces (so a view looking at another wall turns with that wall),
//! - the **depth** keeps its length, because a view is a stretch of wall to show and not a share
//!   of the room. `depth_to_wall_mm` says how far the faced wall is from the line, for a person
//!   who wants the view to stop there ("a simple command: to room boundary").
//!
//! **Rooms with a different number of coarse edges transfer nothing** (the blueprint rule, for
//! the same reason): the result says so and the sheet is still made, without elevation
//! placement. A request may override a view's depth, or ask for it to the wall; the draft is
//! built by the same read the task is made from (`POST .../tasks/rls-preview`), so a preview is
//! the task, not a second opinion.
//!
//! Positions are in the TARGET model's own frame, mm, like every placement in a task. The
//! plug-in does not read them yet.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::rls_tags::{TagPlan, TagRequest};
use super::rls_three_d::ThreeDPlan;
use super::rls_turn::ViewTurn;

mod crop;
mod transfer;
pub use crop::*;
pub use transfer::*;

/// The sizes a sheet can be asked for; the plug-in maps each to a title block family.
pub const SIZES: [&str; 4] = ["a0", "a1", "a2", "a3"];

/// A person's changes to what was worked out, per view.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct DepthOverride {
    pub view_id: i64,
    /// A depth in mm. Wins over `to_wall`.
    #[serde(default)]
    pub depth_mm: Option<f64>,
    /// Look as far as the wall the view faces.
    #[serde(default)]
    pub to_wall: bool,
}

/// What a request adds to making an RLS from a library sheet.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct RlsRequest {
    /// `a0` to `a3`. Absent: the template's own size.
    #[serde(default)]
    pub sheet_size: Option<String>,
    #[serde(default)]
    pub depths: Vec<DepthOverride>,
    /// Replace room layout sheets the room already has.
    #[serde(default)]
    pub overwrite_rls: bool,
    /// Work out which items are tagged where (`rls_tags`) and with what a person decided. Absent:
    /// no tag plan, which also skips reading the room's FF&E.
    #[serde(default)]
    pub tags: Option<TagRequest>,
    /// The rooms, by id, whose base offset their elevations ignore, starting at the level. Every other room's is
    /// honoured.
    #[serde(default)]
    pub ignore_base_offset: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewPlan {
    pub view_id: i64,
    /// Index of the view on its marker.
    pub marker_index: i64,
    pub line_start: [f64; 2],
    pub line_end: [f64; 2],
    /// Unit vector in plan the view looks along.
    pub looks: [f64; 2],
    pub depth_mm: f64,
    /// How far the faced wall is from the line along `looks`; absent when the view meets it too
    /// obliquely to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_to_wall_mm: Option<f64>,
    /// The target room's coarse edge this view faces.
    pub faces_edge: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkerPlan {
    pub marker_id: i64,
    pub location: [f64; 2],
    pub views: Vec<ViewPlan>,
}

/// Where the room tag goes in this room: the model frame, mm. Present when the room tag rule was
/// written against a room boundary (plan decision 27); otherwise the plug-in applies the rule's
/// offset in the plan's axes, as before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomTagPlan {
    pub head: [f64; 2],
    pub rule_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RlsPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_size: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<MarkerPlan>,
    /// Which items are tagged in which view, and which are left for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<TagPlan>,
    /// The room tag's place from its rule's boundary recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_tag: Option<RoomTagPlan>,
    /// Where the new plan view's crop goes ([`plan_crop`]). Absent when the template's crop or either room's
    /// outline is unknown; the plug-in then crops round the room as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_crop: Option<PlanCrop>,
    /// What each new 3D view hides and sees through, in the template's order of 3D viewports
    /// (`rls_three_d::three_ds`). Empty when the template has none or the room's outline is unknown; the plug-in then
    /// hides walls by its own rule and sees through nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub three_ds: Vec<ThreeDPlan>,
    /// This room's outline as the task was made, the target model's frame, mm: what the tasks page draws the 3D cameras
    /// against, and what a camera is turned over again (`task_build::aim_three_ds`). Empty on a task made before it
    /// existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub room_outline: Vec<[f64; 2]>,
    /// The footprints of the doors that open onto or out of this room, the same frame, for the same drawing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<Vec<[f64; 2]>>,
    /// A person's choice when the task was made: the elevations start at the room's level, not at its base offset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_base_offset: bool,
    /// Where a person moved a viewport on the sheet (`tasks::move_viewports`), by the TEMPLATE viewport's id. Absent
    /// means every viewport goes where the template has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewport_moves: Vec<ViewportMove>,
}

/// A viewport's centre on the new sheet, mm from the paper's bottom left corner, y up (the set tasks' own frame).
/// The viewport keeps its size; only where it goes changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportMove {
    pub view_id: i64,
    pub centre_mm: [f64; 2],
}

/// A plan view's crop in this room: a rectangle in the target model's frame, mm, and the offsets of each side from
/// the room's bounding box that it was made from (positive = outside the room).
///
/// With a `turn`, the rectangle is turned by it about its own centre, and `min` and `max` are that centre less and
/// plus half its size: the corners of the crop BEFORE the turn. That is what the plug-in does (crop round the
/// centre, then rotate the crop element about it), and a plug-in that does not know `turn` still crops the right
/// size at the right place, only square to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanCrop {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub offsets_mm: CropOffsets,
    /// How far the new plan view is turned (`rls_turn`); absent when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<ViewTurn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CropOffsets {
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub top: f64,
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

/// `a1` for ` A1 `, or why it is not a size.
pub fn check_size(size: &str) -> Result<String, String> {
    let s = size.trim().to_ascii_lowercase();
    if SIZES.contains(&s.as_str()) {
        Ok(s)
    } else {
        Err(format!("'{size}' is not a sheet size (a0, a1, a2 or a3)"))
    }
}

/// The ISO size a measured sheet is, as `a0`..`a3`: the title block's bounding box is a few mm off
/// its nominal paper (A3 measured 425.8 x 297), so each side may be this share away.
const SIZE_TOLERANCE: f64 = 0.03;

pub fn size_token(width_mm: f64, height_mm: f64) -> Option<&'static str> {
    let (long, short) = if width_mm >= height_mm {
        (width_mm, height_mm)
    } else {
        (height_mm, width_mm)
    };
    [
        ("a0", 1189.0, 841.0),
        ("a1", 841.0, 594.0),
        ("a2", 594.0, 420.0),
        ("a3", 420.0, 297.0),
    ]
    .into_iter()
    .find(|(_, l, sh)| (long - l).abs() <= l * SIZE_TOLERANCE && (short - sh).abs() <= sh * SIZE_TOLERANCE)
    .map(|(token, _, _)| token)
}

/// Whether a sheet shows any elevation viewport.
pub fn has_elevations(sheet: &Value) -> bool {
    sheet
        .get("view_ports")
        .and_then(Value::as_array)
        .is_some_and(|ports| ports.iter().any(|p| p.get("vp_type").and_then(Value::as_str) == Some("elevation")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::blueprint_geometry::{coarse_outline, dot, edges, inside, rotate, sub, Pt};
    use crate::service::elevation_facing::Elevation;
    use serde_json::json;

    /// The measured A3 of the Rumpus sheet (425.8 x 297) is A3, either way round; a size between
    /// two papers is none.
    #[test]
    fn test_a_measured_sheet_is_the_nearest_iso_size_or_none() {
        assert_eq!(size_token(425.8, 297.0), Some("a3"));
        assert_eq!(size_token(297.0, 420.0), Some("a3"));
        assert_eq!(size_token(841.0, 1189.0), Some("a0"));
        assert_eq!(size_token(500.0, 350.0), None);
    }

    fn rect(w: f64, h: f64) -> Vec<Pt> {
        vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
    }

    /// A sheet with one plan viewport cropped to `(min, max)`, as duHast exports it.
    fn plan_sheet(min: [f64; 2], max: [f64; 2]) -> Value {
        json!({"view_ports": [
            {"vp_type": "elevation", "view": {"bounding_box": {"min_x": -9e9, "min_y": -9e9, "max_x": 9e9, "max_y": 9e9}}},
            {"vp_type": "floor plan", "view": {"bounding_box": {"min_x": min[0], "min_y": min[1], "max_x": max[0], "max_y": max[1]}}},
        ]})
    }

    #[test]
    fn the_same_room_gets_the_template_crop_back_exactly() {
        // WC 00.03 as exported: the crop 15 mm outside the room on the left, 301 on the right, 8 mm INSIDE it at the
        // bottom and 40 outside at the top.
        let room = vec![
            (15038.3, 6343.5),
            (18350.3, 6343.5),
            (18350.3, 9111.5),
            (15038.3, 9111.5),
        ];
        let sheet = plan_sheet([15022.9, 6351.3], [18651.3, 9151.2]);
        let c = plan_crop(&sheet, &room, &room).unwrap();
        assert!((c.min[0] - 15022.9).abs() < 1e-6 && (c.min[1] - 6351.3).abs() < 1e-6, "{c:?}");
        assert!((c.max[0] - 18651.3).abs() < 1e-6 && (c.max[1] - 9151.2).abs() < 1e-6, "{c:?}");
        assert!(c.offsets_mm.bottom < 0.0, "a crop inside the room stays inside it");
    }

    #[test]
    fn another_room_keeps_each_side_s_offset_from_its_own_box() {
        let sheet = plan_sheet([-100.0, -200.0], [4300.0, 3400.0]); // left 100, bottom 200, right 300, top 400
        let target: Vec<Pt> = rect(6000.0, 2000.0).iter().map(|&(x, y)| (x + 10_000.0, y + 500.0)).collect();
        let c = plan_crop(&sheet, &rect(4000.0, 3000.0), &target).unwrap();
        assert_eq!(c.min, [9_900.0, 300.0]);
        assert_eq!(c.max, [16_300.0, 2_900.0]);
    }

    /// The template room drawn again at 30 degrees elsewhere: its crop is the template's crop exactly, turned 30
    /// degrees about the turned room's matching point, and says so.
    #[test]
    fn a_room_at_an_angle_gets_the_template_crop_turned_with_it() {
        let sheet = plan_sheet([-100.0, -200.0], [4300.0, 3400.0]); // left 100, bottom 200, right 300, top 400
        let template = rect(4000.0, 3000.0);
        let place = |p: Pt| {
            let q = rotate(p, 30.0);
            (q.0 + 20_000.0, q.1 - 7_000.0)
        };
        let target: Vec<Pt> = template.iter().map(|&p| place(p)).collect();
        let c = plan_crop(&sheet, &template, &target).unwrap();
        let turn = c.turn.unwrap();
        assert!((turn.angle_deg - 30.0).abs() < 1e-9, "{turn:?}");
        assert!(
            (c.max[0] - c.min[0] - 4400.0).abs() < 1e-6 && (c.max[1] - c.min[1] - 3600.0).abs() < 1e-6,
            "{c:?}"
        );
        let want = place((2100.0, 1600.0)); // the template crop's centre, carried with the room
        let centre = ((c.min[0] + c.max[0]) / 2.0, (c.min[1] + c.max[1]) / 2.0);
        assert!(
            (centre.0 - want.0).abs() < 1e-6 && (centre.1 - want.1).abs() < 1e-6,
            "{centre:?} {want:?}"
        );
        assert_eq!(c.offsets_mm, CropOffsets { left: 100.0, right: 300.0, bottom: 200.0, top: 400.0 });
    }

    #[test]
    fn no_crop_or_no_plan_viewport_gives_none() {
        assert!(plan_crop(&json!({"view_ports": []}), &rect(1.0, 1.0), &rect(1.0, 1.0)).is_none());
        let bare = json!({"view_ports": [{"vp_type": "floor plan", "view": {}}]});
        assert!(plan_crop(&bare, &rect(1.0, 1.0), &rect(1.0, 1.0)).is_none());
    }

    /// A sheet whose one marker sits at the middle of a 4 m x 3 m room with its four views
    /// looking at the four walls, each 2.5 m deep and 2 m wide.
    fn sheet() -> Value {
        let view = |id: i64, index: i64, look: (f64, f64), line: ([f64; 2], [f64; 2])| {
            json!({ "vp_type": "elevation", "view_id": id, "view": {
                "marker_id": 7, "marker_index": index,
                "marker_location": {"x": 2000.0, "y": 1500.0, "z": 0.0},
                "view_direction": {"x": -look.0, "y": -look.1, "z": 0.0},
                "line_start": {"x": line.0[0], "y": line.0[1], "z": 0.0},
                "line_end": {"x": line.1[0], "y": line.1[1], "z": 0.0},
                "view_depth": 2500.0, "far_clip_mode": 1 } })
        };
        // Each line is 0.5 m in front of the marker, towards its wall, and sees 2 m of it.
        json!({ "view_ports": [
            view(1, 0, (0.0, -1.0), ([1000.0, 1000.0], [3000.0, 1000.0])),
            view(2, 1, (1.0, 0.0), ([2500.0, 500.0], [2500.0, 2500.0])),
            view(3, 2, (0.0, 1.0), ([3000.0, 2000.0], [1000.0, 2000.0])),
            view(4, 3, (-1.0, 0.0), ([1500.0, 2500.0], [1500.0, 500.0])),
        ]})
    }

    #[test]
    fn a_bigger_room_keeps_the_marker_in_the_middle_and_the_depth_as_it_was() {
        let (markers, notes) = transfer(&sheet(), &rect(4000.0, 3000.0), &rect(6000.0, 4000.0), &RlsRequest::default());
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(markers.len(), 1);
        let m = &markers[0];
        // Marker 2 m along the 4 m wall and 1.5 m off it: the middle along, the same distance off.
        // Placed from the lowest view (index 0, which faces the bottom wall), so x is half of 6 m.
        assert!((m.location[0] - 3000.0).abs() < 1e-6, "{:?}", m.location);
        assert!((m.location[1] - 1500.0).abs() < 1e-6);
        assert_eq!(m.views.len(), 4);
        let bottom = m.views.iter().find(|v| v.view_id == 1).unwrap();
        assert!((bottom.depth_mm - 2500.0).abs() < 1e-9);
        assert_eq!(bottom.faces_edge, 0);
        assert!((bottom.looks[1] + 1.0).abs() < 1e-9);
        // The wall is 1 m from the line (the marker is 1.5 m off it, the line 0.5 m nearer), and
        // that is what "to the wall" gives.
        assert!((bottom.depth_to_wall_mm.unwrap() - 1000.0).abs() < 1e-6);
        assert!(
            (bottom.line_start[1] - 1000.0).abs() < 1e-6,
            "the line keeps its place relative to the marker"
        );
        // The line keeps its 2 m width, centred on the marker.
        assert!((bottom.line_end[0] - bottom.line_start[0] - 2000.0).abs() < 1e-6);
    }

    #[test]
    fn a_marker_with_no_exported_point_is_found_where_its_view_axes_cross() {
        // The template's four lines are dragged by different amounts from a marker at (2000, 1500).
        let mut s = sheet();
        for vp in s["view_ports"].as_array_mut().unwrap() {
            vp["view"].as_object_mut().unwrap().remove("marker_location");
        }
        let (markers, _) = transfer(&s, &rect(4000.0, 3000.0), &rect(4000.0, 3000.0), &RlsRequest::default());
        let m = &markers[0];
        assert!((m.location[0] - 2000.0).abs() < 1e-6, "{:?}", m.location);
        assert!((m.location[1] - 1500.0).abs() < 1e-6, "{:?}", m.location);
    }

    #[test]
    fn a_marker_with_eight_views_is_still_found_where_their_axes_cross() {
        // Views every 45 degrees round a marker at (2000, 1500), each line a different distance in front
        // of it and centred on its axis: eight axes through one point, however far each line was dragged.
        let marker = (2000.0_f64, 1500.0_f64);
        let views: Vec<Elevation> = (0..8)
            .map(|k| {
                let a = f64::from(k) * std::f64::consts::FRAC_PI_4;
                let looks = [a.cos(), a.sin()];
                let along = [-a.sin(), a.cos()];
                let dist = 400.0 + 150.0 * f64::from(k);
                let centre = (marker.0 + looks[0] * dist, marker.1 + looks[1] * dist);
                Elevation {
                    view_id: i64::from(k),
                    sheet_centre: None,
                    marker_id: Some(7),
                    marker_index: Some(i64::from(k)),
                    line_start: Some([centre.0 - along[0] * 900.0, centre.1 - along[1] * 900.0, 0.0]),
                    line_end: Some([centre.0 + along[0] * 900.0, centre.1 + along[1] * 900.0, 0.0]),
                    looks: Some(looks),
                    depth_mm: None,
                    faces: Vec::new(),
                    wall: None,
                    findings: Vec::new(),
                }
            })
            .collect();
        let refs: Vec<&Elevation> = views.iter().collect();
        let found = marker_from_view_axes(&refs, &views[0]);
        assert!((found.0 - marker.0).abs() < 1e-6 && (found.1 - marker.1).abs() < 1e-6, "{found:?}");
    }

    #[test]
    fn a_room_turned_a_quarter_turn_turns_the_views_with_it() {
        // The same 4 x 3 room, wound from another corner and turned 90 degrees: the views still
        // face the walls they faced, whatever their coordinates.
        let turned: Vec<Pt> = rect(4000.0, 3000.0).iter().map(|&(x, y)| (-y + 10_000.0, x + 5_000.0)).collect();
        let (markers, notes) = transfer(&sheet(), &rect(4000.0, 3000.0), &turned, &RlsRequest::default());
        assert!(notes.is_empty(), "{notes:?}");
        let m = &markers[0];
        let bottom = m.views.iter().find(|v| v.view_id == 1).unwrap();
        // The bottom wall became the one at x = 10000 - 0... look straight at it, whatever that is.
        let g = edges(&coarse_outline(&turned));
        let wall = &g[bottom.faces_edge];
        assert!(
            (dot(wall.n, (-bottom.looks[0], -bottom.looks[1])) - 1.0).abs() < 1e-9,
            "the view looks straight at its wall"
        );
        // And the marker is inside the room, 1.5 m off that wall.
        assert!((dot(sub((m.location[0], m.location[1]), wall.a), wall.n) - 1500.0).abs() < 1e-6);
    }

    #[test]
    fn depth_can_be_overridden_to_a_length_or_to_the_wall() {
        let request = RlsRequest {
            sheet_size: None,
            overwrite_rls: false,
            tags: None,
            ignore_base_offset: Vec::new(),
            depths: vec![
                DepthOverride { view_id: 1, depth_mm: Some(900.0), to_wall: false },
                DepthOverride { view_id: 2, depth_mm: None, to_wall: true },
            ],
        };
        let (markers, _) = transfer(&sheet(), &rect(4000.0, 3000.0), &rect(4000.0, 3000.0), &request);
        let v = |id| markers[0].views.iter().find(|x| x.view_id == id).unwrap().clone();
        assert_eq!(v(1).depth_mm, 900.0);
        assert!((v(2).depth_mm - v(2).depth_to_wall_mm.unwrap()).abs() < 1e-9);
        assert_eq!(v(3).depth_mm, 2500.0, "an untouched view keeps the template's depth");
    }

    #[test]
    fn rooms_with_different_edge_counts_are_placed_by_side_and_say_so() {
        let l_room = vec![
            (0.0, 0.0),
            (4000.0, 0.0),
            (4000.0, 1500.0),
            (2000.0, 1500.0),
            (2000.0, 3000.0),
            (0.0, 3000.0),
        ];
        let (markers, notes) = transfer(&sheet(), &rect(4000.0, 3000.0), &l_room, &RlsRequest::default());
        assert_eq!(notes.len(), 1);
        let views = &markers[0].views;
        assert_eq!(views.len(), 4);
        // the bottom view spans the 4 m side and reaches it
        let bottom = views.iter().find(|v| v.view_id == 1).unwrap();
        assert!((bottom.line_end[0] - bottom.line_start[0] - 4000.0).abs() < 1e-6, "{bottom:?}");
        assert!((bottom.line_start[1] - bottom.depth_to_wall_mm.unwrap()).abs() < 1e-6, "{bottom:?}");
        assert!(inside((markers[0].location[0], markers[0].location[1]), &l_room, 1.0));
        assert!(notes[0].contains("4 walls") && notes[0].contains("6"));
    }

    #[test]
    fn a_sheet_with_no_elevations_has_nothing_to_say() {
        let (markers, notes) = transfer(
            &json!({ "view_ports": [] }),
            &rect(4000.0, 3000.0),
            &rect(4000.0, 3000.0),
            &RlsRequest::default(),
        );
        assert!(markers.is_empty() && notes.is_empty());
    }

    #[test]
    fn sizes_are_checked_and_lowercased() {
        assert_eq!(check_size(" A1 ").unwrap(), "a1");
        assert!(check_size("a4").is_err());
    }
}
