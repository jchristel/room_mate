use roommate_shared::settings::BlueprintAuditPolicy;

use super::support::face_of;
use super::*;
use crate::service::blueprint_geometry::Pt;
use crate::service::blueprint_model::{Hosting, ItemClass, KitPart, Property};

fn policy() -> BlueprintAuditPolicy {
    BlueprintAuditPolicy::default()
}

fn level_hosting() -> Hosting {
    Hosting {
        placement_type: Some("OneLevelBased".into()),
        host_kind: None,
        face_hosted: false,
    }
}

fn item(id: &str, code: Option<&str>, at: Pt) -> Layout {
    Layout {
        gone: None,
        id: id.to_string(),
        code: code.map(str::to_string),
        type_name: format!("type-{id}"),
        family_name: None,
        centre: at,
        facing: (1.0, 0.0),
        ends: None,
        hosting: Some(level_hosting()),
        class: ItemClass::Free,
        kit: None,
        mirrored: None,
        parameters: Vec::new(),
    }
}

fn element(id: &str, code: Option<&str>, at: Pt) -> Element {
    Element {
        id: id.to_string(),
        unique_id: Some(format!("u-{id}")),
        code: code.map(str::to_string),
        type_name: format!("type-{id}"),
        family_name: None,
        centre: Some(at),
        insertion: None,
        facing: Some((1.0, 0.0)),
        ends: None,
        hosting: level_hosting(),
        kit: None,
        mirrored: None,
        properties: None,
        placed_item: None,
        ring: None,
        type_properties: None,
    }
}

fn placed_for(mut e: Element, item: &str) -> Element {
    e.placed_item = Some(item.to_string());
    e
}

#[test]
fn what_a_task_placed_is_paired_to_its_item_at_any_distance_and_two_swapped_read_as_moved() {
    let layout = [
        item("a", Some("GUARD"), (0.0, 0.0)),
        item("b", Some("GUARD"), (3000.0, 0.0)),
    ];
    let swapped = [
        placed_for(element("1", Some("GUARD"), (3000.0, 0.0)), "a"),
        placed_for(element("2", Some("GUARD"), (0.0, 0.0)), "b"),
    ];
    let a = audit(&layout, &swapped, true, &policy());
    assert_eq!(RoomState::Tracked, a.state);
    assert_eq!(
        vec![
            (VerdictKind::Moved, Some("a"), Some("1")),
            (VerdictKind::Moved, Some("b"), Some("2"))
        ],
        kinds(&a)
    );
    assert!(a.verdicts.iter().all(|v| v.paired_by == Some(PairedBy::Ledger)));
}

#[test]
fn a_record_is_taken_before_a_nearer_unrecorded_element_and_the_rest_match_by_place() {
    let layout = [
        item("a", Some("GUARD"), (0.0, 0.0)),
        item("b", Some("GUARD"), (3000.0, 0.0)),
    ];
    let found = [
        element("hand", Some("GUARD"), (0.0, 0.0)),
        placed_for(element("ours", Some("GUARD"), (200.0, 0.0)), "a"),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(RoomState::Mixed, a.state);
    assert_eq!(3, a.verdicts.len());
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(1, count(&a, VerdictKind::Extra));
    assert!(kinds(&a).contains(&(VerdictKind::Moved, Some("a"), Some("ours"))));
}

#[test]
fn a_recorded_element_whose_code_changed_is_not_paired_by_the_record() {
    let layout = [item("a", Some("GUARD"), (0.0, 0.0))];
    let found = [placed_for(element("1", Some("RAIL"), (2000.0, 0.0)), "a")];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(1, count(&a, VerdictKind::Foreign));
}

fn kinds(a: &Audit) -> Vec<(VerdictKind, Option<&str>, Option<&str>)> {
    a.verdicts
        .iter()
        .map(|v| (v.kind, v.item_id.as_deref(), v.element_id.as_deref()))
        .collect()
}

fn count(a: &Audit, kind: VerdictKind) -> usize {
    a.counts.get(&kind).copied().unwrap_or(0)
}

#[test]
fn an_empty_room_misses_every_item_and_says_so() {
    let layout = [
        item("a", Some("BED"), (0.0, 0.0)),
        item("b", Some("DESK"), (1000.0, 0.0)),
    ];
    let a = audit(&layout, &[], true, &policy());
    assert_eq!(RoomState::Empty, a.state);
    assert_eq!(2, count(&a, VerdictKind::Missing));
    assert_eq!(2, a.layout_items);
    assert_eq!(0, a.elements);
}

#[test]
fn an_element_on_its_item_is_in_place_and_one_near_it_is_moved() {
    let layout = [
        item("a", Some("BED"), (0.0, 0.0)),
        item("b", Some("DESK"), (5000.0, 0.0)),
    ];
    let found = [
        element("e1", Some("BED"), (3.0, 4.0)),
        element("e2", Some("DESK"), (5300.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(RoomState::Untracked, a.state);
    assert_eq!(
        vec![
            (VerdictKind::InPlace, Some("a"), Some("e1")),
            (VerdictKind::Moved, Some("b"), Some("e2")),
        ],
        kinds(&a)
    );
    let moved = a.verdicts.iter().find(|v| v.kind == VerdictKind::Moved).unwrap();
    assert_eq!(Some(300.0), moved.distance_mm);
    assert_eq!(Some("u-e2".to_string()), moved.unique_id);
}

#[test]
fn the_tolerances_are_the_projects_not_constants() {
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let found = [element("e", Some("BED"), (40.0, 0.0))];
    assert_eq!(
        VerdictKind::Moved,
        audit(&layout, &found, true, &policy()).verdicts[0].kind,
        "40 mm is beyond 5"
    );
    let loose = BlueprintAuditPolicy { place_tolerance_mm: 50.0, ..BlueprintAuditPolicy::default() };
    assert_eq!(VerdictKind::InPlace, audit(&layout, &found, true, &loose).verdicts[0].kind);
    let tight = BlueprintAuditPolicy { near_tolerance_mm: 30.0, ..BlueprintAuditPolicy::default() };
    let crowded = [
        element("e", Some("BED"), (40.0, 0.0)),
        element("other", Some("BED"), (9000.0, 0.0)),
    ];
    let a = audit(&layout, &crowded, true, &tight);
    assert_eq!(
        1,
        count(&a, VerdictKind::Missing),
        "beyond near, with two beds in the room: the element and the item are separate"
    );
}

#[test]
fn facing_the_wrong_way_in_the_right_place_is_moved_with_the_turn() {
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let mut turned = element("e", Some("BED"), (0.0, 0.0));
    turned.facing = Some((0.0, 1.0));
    let a = audit(&layout, &[turned], true, &policy());
    let v = &a.verdicts[0];
    assert_eq!(VerdictKind::Moved, v.kind);
    assert!((v.turn_deg.unwrap() - 90.0).abs() < 1e-9);
    // Within the turn tolerance it agrees.
    let mut nearly = element("e", Some("BED"), (0.0, 0.0));
    nearly.facing = Some((4.0_f64.to_radians().cos(), 4.0_f64.to_radians().sin()));
    assert_eq!(VerdictKind::InPlace, audit(&layout, &[nearly], true, &policy()).verdicts[0].kind);
    // An element that states no facing is not failed on it: nothing to disagree with.
    let mut silent = element("e", Some("BED"), (0.0, 0.0));
    silent.facing = None;
    assert_eq!(VerdictKind::InPlace, audit(&layout, &[silent], true, &policy()).verdicts[0].kind);
}

#[test]
fn the_same_code_far_away_is_not_the_item_when_the_room_has_more_than_one_of_it() {
    // Two beds in the room, one in the layout: the far one may be a different bed placed on purpose, and pairing it
    // would move it. Only the one near the item is its pair.
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let found = [
        element("far", Some("BED"), (4000.0, 0.0)),
        element("farther", Some("BED"), (8000.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(2, count(&a, VerdictKind::Extra));
    assert_eq!(0, count(&a, VerdictKind::Moved));
    assert!(a.verdicts.iter().all(|v| v.paired_by.is_none()));
}

#[test]
fn the_only_item_and_the_only_element_of_a_code_pair_at_any_distance_and_say_how() {
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let found = [element("far", Some("BED"), (4000.0, 0.0))];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(vec![(VerdictKind::Moved, Some("a"), Some("far"))], kinds(&a));
    let v = &a.verdicts[0];
    assert_eq!(Some(PairedBy::Count), v.paired_by, "an inference from the count, said so");
    assert!((v.distance_mm.unwrap() - 4000.0).abs() < 1e-9);
    // A pair made by place says nothing of the sort.
    let near = audit(&layout, &[element("e", Some("BED"), (40.0, 0.0))], true, &policy());
    assert_eq!(None, near.verdicts[0].paired_by);
    // And one with no place to measure from is not paired.
    let mut nowhere = element("e", Some("BED"), (0.0, 0.0));
    nowhere.centre = None;
    let a = audit(&layout, &[nowhere], true, &policy());
    assert_eq!(0, count(&a, VerdictKind::Moved));
}

#[test]
fn a_missing_chair_and_a_moved_desk_are_told_apart_by_count() {
    // The BED 01 test: the desk moved far (one desk each side), the chair is gone (one in the layout, none in the room).
    let layout = [
        item("chair", Some("CHAIR"), (0.0, 0.0)),
        item("desk", Some("DESK"), (1000.0, 0.0)),
    ];
    let found = [element("desk2", Some("DESK"), (5000.0, 2000.0))];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(1, count(&a, VerdictKind::Moved));
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(0, count(&a, VerdictKind::Extra));
}

#[test]
fn more_elements_than_items_of_a_code_is_surplus_and_a_code_the_layout_lacks_is_foreign() {
    let layout = [item("a", Some("GUARD"), (0.0, 0.0))];
    let found = [
        element("g1", Some("GUARD"), (0.0, 0.0)),
        element("g2", Some("GUARD"), (1000.0, 0.0)),
        element("chair", Some("CHAIR"), (2000.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(1, count(&a, VerdictKind::InPlace));
    assert_eq!(1, count(&a, VerdictKind::Surplus), "two guards where the layout has one");
    assert_eq!(1, count(&a, VerdictKind::Foreign), "not in code: not the blueprint's");
    assert_eq!(0, count(&a, VerdictKind::Missing));
}

#[test]
fn another_code_standing_where_an_item_should_is_one_substitution_not_a_missing_and_a_foreign() {
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let found = [element("e", Some("SOFA"), (2.0, 0.0))];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(vec![(VerdictKind::Substituted, Some("a"), Some("e"))], kinds(&a));
    // Not within the place tolerance: two separate findings.
    let a = audit(&layout, &[element("e", Some("SOFA"), (300.0, 0.0))], true, &policy());
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(1, count(&a, VerdictKind::Foreign));
}

#[test]
fn two_items_of_one_code_pair_by_smallest_total_distance_not_greedy_nearest() {
    // Items at 0 and 100; elements at 60 and 160. The single nearest pair is (100, 60) at 40, which would
    // leave (0, 160) at 160 -- a total of 200. The best pairing is (0, 60) and (100, 160): 120.
    let layout = [item("a", Some("C"), (0.0, 0.0)), item("b", Some("C"), (100.0, 0.0))];
    let found = [
        element("e60", Some("C"), (60.0, 0.0)),
        element("e160", Some("C"), (160.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    let pair = |item: &str| a.verdicts.iter().find(|v| v.item_id.as_deref() == Some(item)).unwrap().element_id.clone();
    assert_eq!(Some("e60".to_string()), pair("a"));
    assert_eq!(Some("e160".to_string()), pair("b"));
}

#[test]
fn a_swap_is_found_when_the_elements_are_the_items_the_other_way_round() {
    let layout = [
        item("left", Some("C"), (0.0, 0.0)),
        item("right", Some("C"), (1000.0, 0.0)),
    ];
    let found = [
        element("p", Some("C"), (1000.0, 0.0)),
        element("q", Some("C"), (0.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(2, count(&a, VerdictKind::InPlace), "same code, so which is which does not matter");
}

#[test]
fn more_items_than_elements_leaves_the_far_item_missing() {
    let layout = [item("a", Some("C"), (0.0, 0.0)), item("b", Some("C"), (3000.0, 0.0))];
    let a = audit(&layout, &[element("e", Some("C"), (3010.0, 0.0))], true, &policy());
    assert_eq!(
        vec![
            (VerdictKind::Moved, Some("b"), Some("e")),
            (VerdictKind::Missing, Some("a"), None)
        ],
        kinds(&a),
        "the element belongs to the item it is near, so the other is the one missing"
    );
}

#[test]
fn an_item_or_element_with_no_code_is_flagged_and_never_matched() {
    let layout = [item("a", None, (0.0, 0.0)), item("b", Some("BED"), (5000.0, 0.0))];
    let found = [
        element("nocode", None, (0.0, 0.0)),
        element("bed", Some("BED"), (5000.0, 0.0)),
    ];
    let a = audit(&layout, &found, true, &policy());
    assert_eq!(2, count(&a, VerdictKind::NoCode), "one on each side");
    assert_eq!(1, count(&a, VerdictKind::InPlace));
    assert_eq!(
        0,
        count(&a, VerdictKind::Substituted),
        "an element with no code is not a substitute either"
    );
    let flags: Vec<Side> = a
        .verdicts
        .iter()
        .filter(|v| v.kind == VerdictKind::NoCode)
        .filter_map(|v| v.side)
        .collect();
    assert!(flags.contains(&Side::Layout) && flags.contains(&Side::Room));
}

#[test]
fn supported_needs_the_placement_type_and_the_host_together() {
    let h = |p: Option<&str>, k: Option<&str>, face: bool| {
        supported(Some(&Hosting {
            placement_type: p.map(str::to_string),
            host_kind: k.map(str::to_string),
            face_hosted: face,
        }))
    };
    assert_eq!(Support::Yes, h(Some("OneLevelBased"), None, false));
    assert_eq!(Support::Yes, h(Some("TwoLevelsBased"), None, false));
    assert_eq!(
        Support::Yes,
        h(Some("WorkPlaneBased"), Some("Levels"), false),
        "a work plane that is a level"
    );
    assert_eq!(Support::Yes, h(Some("OneLevelBased"), Some("Levels"), false));
    // The cases measured on a real model that one fact alone gets wrong:
    assert_eq!(Support::No(Unsupported::FaceHosted), h(Some("WorkPlaneBased"), None, true));
    for host in ["Roofs", "Stairs", "Generic Models"] {
        assert_eq!(
            Support::No(Unsupported::FaceHosted),
            h(Some("WorkPlaneBased"), Some(host), true),
            "{host}"
        );
    }
    // a ceiling's underside, a floor's top, a wall's face and a level's plane (where a floor item is placed) are judged by plan point
    for host in ["Ceilings", "Floors", "Levels", " ceilings ", "Walls"] {
        assert_eq!(Support::Yes, h(Some("WorkPlaneBased"), Some(host), true), "{host}");
    }
    assert_eq!(
        Support::No(Unsupported::FaceHosted),
        h(Some("OneLevelBased"), Some("Ceilings"), true),
        "only a work plane family hangs on a face"
    );
    assert_eq!(
        Support::No(Unsupported::Placement),
        h(Some("OneLevelBasedHosted"), None, false),
        "wall hosted, host empty"
    );
    assert_eq!(
        Support::No(Unsupported::Placement),
        h(Some("CurveBased"), None, false),
        "line based, host empty"
    );
    assert_eq!(
        Support::No(Unsupported::WorkPlaneNotOnLevel),
        h(Some("WorkPlaneBased"), None, false),
        "`<not associated>`"
    );
    assert_eq!(Support::No(Unsupported::Placement), h(Some("OneLevelBased"), Some("Floors"), false));
    // Cannot tell is not level-based:
    assert_eq!(Support::No(Unsupported::PlacementUnknown), h(None, None, false));
    assert_eq!(Support::No(Unsupported::PlacementUnknown), supported(None));
    assert_eq!(
        Support::Yes,
        h(Some("WorkPlaneBased"), Some(" levels "), false),
        "a category name is compared without case"
    );
}

#[test]
fn unsupported_items_are_flagged_on_either_side_and_never_compared_or_counted_missing() {
    let mut wall = element("socket", Some("GPO"), (0.0, 0.0));
    wall.hosting = Hosting {
        placement_type: Some("OneLevelBasedHosted".into()),
        host_kind: Some("Walls".into()),
        face_hosted: false,
    };
    let mut layout_socket = item("gpo", Some("GPO"), (0.0, 0.0));
    layout_socket.hosting = wall.hosting.clone().into();
    let a = audit(
        &[layout_socket, item("bed", Some("BED"), (3000.0, 0.0))],
        &[wall, element("b", Some("BED"), (3000.0, 0.0))],
        true,
        &policy(),
    );
    assert_eq!(2, count(&a, VerdictKind::UnsupportedHost));
    assert_eq!(0, count(&a, VerdictKind::Missing), "an item out of scope is not missing");
    assert_eq!(0, count(&a, VerdictKind::Foreign), "an element out of scope is not foreign");
    assert_eq!(1, count(&a, VerdictKind::InPlace));
    let why: Vec<Unsupported> = a.verdicts.iter().filter_map(|v| v.unsupported).collect();
    assert_eq!(vec![Unsupported::Placement, Unsupported::Placement], why);
}

#[test]
fn a_blueprint_captured_before_hosting_was_recorded_is_judged_by_size_and_says_how_much_is_assumed() {
    let mut old_free = item("bed", Some("BED"), (0.0, 0.0));
    old_free.hosting = None;
    let mut old_device = item("gpo", Some("GPO"), (500.0, 0.0));
    old_device.hosting = None;
    old_device.class = ItemClass::WallDevice;
    let a = audit(&[old_free, old_device], &[element("b", Some("BED"), (0.0, 0.0))], true, &policy());
    assert_eq!(1, a.placement_assumed, "the free item rests on an assumption, and that is counted");
    assert_eq!(1, count(&a, VerdictKind::InPlace));
    let flagged = a.verdicts.iter().find(|v| v.kind == VerdictKind::UnsupportedHost).unwrap();
    assert_eq!(Some(Unsupported::WallDevice), flagged.unsupported);
}

#[test]
fn a_room_the_blueprint_does_not_fit_is_judged_by_code_alone() {
    let layout = [
        item("a", Some("BED"), (0.0, 0.0)),
        item("b", Some("BED"), (900.0, 0.0)),
        item("c", Some("DESK"), (0.0, 0.0)),
    ];
    let found = [
        element("e1", Some("BED"), (9999.0, 9999.0)),
        element("e2", Some("CHAIR"), (0.0, 0.0)),
    ];
    let a = audit(&layout, &found, false, &policy());
    assert_eq!(RoomState::CannotJudge, a.state);
    assert_eq!(1, count(&a, VerdictKind::PresentByCode));
    assert_eq!(2, count(&a, VerdictKind::Missing), "a second bed and the desk");
    assert_eq!(1, count(&a, VerdictKind::Foreign));
    assert!(a.verdicts.iter().all(|v| v.distance_mm.is_none()), "no positions, so no distances");
}

#[test]
fn the_same_room_gives_the_same_answer_in_the_same_order() {
    let layout = [item("b", Some("C"), (1000.0, 0.0)), item("a", Some("C"), (0.0, 0.0))];
    let found = [
        element("y", Some("C"), (1000.0, 0.0)),
        element("x", Some("C"), (0.0, 0.0)),
    ];
    let first = serde_json::to_string(&audit(&layout, &found, true, &policy())).unwrap();
    let again = serde_json::to_string(&audit(&layout, &found, true, &policy())).unwrap();
    assert_eq!(first, again);
}

#[test]
fn an_element_with_no_position_is_never_paired() {
    let layout = [item("a", Some("C"), (0.0, 0.0))];
    let mut lost = element("e", Some("C"), (0.0, 0.0));
    lost.centre = None;
    let a = audit(&layout, &[lost], true, &policy());
    assert_eq!(1, count(&a, VerdictKind::Missing));
    assert_eq!(1, count(&a, VerdictKind::Extra));
}

fn part(depth: u32, family: &str, type_name: &str) -> KitPart {
    KitPart {
        depth,
        family_name: Some(family.to_string()),
        type_name: Some(type_name.to_string()),
    }
}

fn with_kit(mut l: Layout, kit: Option<Vec<KitPart>>) -> Layout {
    l.kit = kit;
    l
}

/// Handedness is compared only when both sides state it, and an element the other way round is never `in_place`; a
/// moved one stays `moved` and says so.
#[test]
fn test_a_mirrored_difference_is_reported_and_unknown_is_not_a_difference() {
    let judge = |item_mirrored: Option<bool>, element_mirrored: Option<bool>, at: Pt| {
        let mut l = item("a", Some("C1"), (0.0, 0.0));
        l.mirrored = item_mirrored;
        let mut e = element("1", Some("C1"), at);
        e.mirrored = element_mirrored;
        let out = audit(&[l], &[e], true, &BlueprintAuditPolicy::default());
        (out.verdicts[0].kind, out.verdicts[0].mirror_differs)
    };
    assert_eq!(judge(Some(true), Some(false), (0.0, 0.0)), (VerdictKind::MirrorDiffers, true));
    assert_eq!(judge(Some(true), Some(true), (0.0, 0.0)), (VerdictKind::InPlace, false));
    assert_eq!(judge(None, Some(true), (0.0, 0.0)), (VerdictKind::InPlace, false));
    assert_eq!(judge(Some(false), None, (0.0, 0.0)), (VerdictKind::InPlace, false));
    assert_eq!(judge(Some(false), Some(true), (200.0, 0.0)), (VerdictKind::Moved, true));
}

#[test]
fn test_a_ticked_parameter_that_differs_is_reported_and_unknown_or_unticked_is_not() {
    let prop = |name: &str, value: &str| Property { name: name.to_string(), value: value.to_string() };
    let judge = |wanted: Vec<Property>, found: Option<Vec<Property>>, at: Pt| {
        let mut l = item("a", Some("C1"), (0.0, 0.0));
        l.parameters = wanted;
        let mut e = element("1", Some("C1"), at);
        e.properties = found;
        let out = audit(&[l], &[e], true, &BlueprintAuditPolicy::default());
        (out.verdicts[0].kind, out.verdicts[0].parameters_differ.clone())
    };
    let width = || vec![prop("WIDTH_BVN", "1182.0")];
    assert_eq!(
        judge(width(), Some(vec![prop("WIDTH_BVN", "1140.0")]), (0.0, 0.0)),
        (VerdictKind::ParametersDiffer, vec!["WIDTH_BVN".to_string()])
    );
    assert_eq!(
        judge(width(), Some(vec![prop("WIDTH_BVN", "1182.00000000")]), (0.0, 0.0)),
        (VerdictKind::InPlace, vec![])
    );
    assert_eq!(judge(width(), None, (0.0, 0.0)), (VerdictKind::InPlace, vec![]), "no properties recorded");
    assert_eq!(
        judge(vec![], Some(vec![prop("WIDTH_BVN", "1.0")]), (0.0, 0.0)),
        (VerdictKind::InPlace, vec![]),
        "nothing ticked"
    );
    assert_eq!(
        judge(width(), Some(vec![prop("WIDTH_BVN", "1140.0")]), (200.0, 0.0)),
        (VerdictKind::Moved, vec!["WIDTH_BVN".to_string()]),
        "a moved pair carries the flag"
    );
}

fn with_element_kit(mut e: Element, kit: Option<Vec<KitPart>>) -> Element {
    e.kit = kit;
    e
}

#[test]
fn the_same_parts_are_the_same_kit_and_the_verdict_stays_in_place() {
    let kit = vec![part(1, "Handle", "H1"), part(1, "Handle", "H1"), part(2, "Screw", "S")];
    let a = audit(
        &[with_kit(item("a", Some("C"), (0.0, 0.0)), Some(kit.clone()))],
        &[with_element_kit(element("e", Some("C"), (0.0, 0.0)), Some(kit))],
        true,
        &policy(),
    );
    assert_eq!(VerdictKind::InPlace, a.verdicts[0].kind);
    assert_eq!(Some(KitState::Same), a.verdicts[0].kit);
    assert_eq!(0, a.kit_unknown);
}

#[test]
fn right_place_different_parts_is_kit_differs_never_in_place_and_names_the_parts() {
    // Two handles against one, and a part one level deeper than it should be.
    let want = vec![part(1, "Handle", "H1"), part(1, "Handle", "H1")];
    let have = vec![part(1, "Handle", "H1"), part(2, "Handle", "H1")];
    let a = audit(
        &[with_kit(item("a", Some("C"), (0.0, 0.0)), Some(want))],
        &[with_element_kit(element("e", Some("C"), (0.0, 0.0)), Some(have))],
        true,
        &policy(),
    );
    let v = &a.verdicts[0];
    assert_eq!(VerdictKind::KitDiffers, v.kind);
    let diff = v.kit_diff.as_ref().unwrap();
    assert_eq!(vec![part(1, "Handle", "H1")], diff.missing, "one handle short at depth 1");
    assert_eq!(
        vec![part(2, "Handle", "H1")],
        diff.extra,
        "and one at depth 2 that the blueprint does not have"
    );
    assert_eq!(1, count(&a, VerdictKind::KitDiffers));
    assert_eq!(0, count(&a, VerdictKind::InPlace));
}

#[test]
fn a_kit_that_one_side_cannot_state_is_unknown_never_agreement() {
    for (want, have) in [
        (None, Some(vec![])),
        (Some(vec![]), None),
        (None, None),
        (Some(vec![part(1, "H", "1")]), None),
    ] {
        let a = audit(
            &[with_kit(item("a", Some("C"), (0.0, 0.0)), want)],
            &[with_element_kit(element("e", Some("C"), (0.0, 0.0)), have)],
            true,
            &policy(),
        );
        assert_eq!(VerdictKind::InPlace, a.verdicts[0].kind, "no evidence is not a difference");
        assert_eq!(Some(KitState::Unknown), a.verdicts[0].kit);
        assert_eq!(1, a.kit_unknown);
    }
}

#[test]
fn a_family_with_no_parts_on_both_sides_is_the_same_kit() {
    let a = audit(
        &[with_kit(item("a", Some("C"), (0.0, 0.0)), Some(vec![]))],
        &[with_element_kit(element("e", Some("C"), (0.0, 0.0)), Some(vec![]))],
        true,
        &policy(),
    );
    assert_eq!(Some(KitState::Same), a.verdicts[0].kit);
}

#[test]
fn a_moved_host_keeps_its_verdict_and_carries_the_kit_difference_beside_it() {
    let a = audit(
        &[with_kit(
            item("a", Some("C"), (0.0, 0.0)),
            Some(vec![part(1, "H", "1")]),
        )],
        &[with_element_kit(element("e", Some("C"), (300.0, 0.0)), Some(vec![]))],
        true,
        &policy(),
    );
    assert_eq!(VerdictKind::Moved, a.verdicts[0].kind, "where it is is the bigger finding");
    assert_eq!(Some(KitState::Differs), a.verdicts[0].kit);
}

fn host_item(parts: &[(&str, &str, &str, &str)], placement: Option<&str>) -> crate::contract::Item {
    let sub: Vec<serde_json::Value> = parts
        .iter()
        .map(|(id, parent, family, type_name)| {
            serde_json::json!({ "id": id, "parent_id": parent, "family_name": family, "type_name": type_name })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "id": "host", "level_id": "1", "category": "Casework", "type_id": "t", "type_name": "Cupboard",
        "placement_type": placement, "sub_components": sub,
    }))
    .unwrap()
}

#[test]
fn a_kit_is_read_by_depth_from_the_parent_chain_and_sorted() {
    use crate::service::blueprint_capture::kit_of;
    let item = host_item(
        &[
            ("3", "2", "Screw", "S"),
            ("1", "host", "Handle", "H1"),
            ("2", "1", "Cap", "C"),
            ("4", "host", "Handle", "H1"),
        ],
        Some("OneLevelBased"),
    );
    assert_eq!(
        Some(vec![
            part(1, "Handle", "H1"),
            part(1, "Handle", "H1"),
            part(2, "Cap", "C"),
            part(3, "Screw", "S")
        ]),
        kit_of(&item),
        "a direct child is depth 1, a part nested in it 2, and so on; element ids are not part of the kit"
    );
}

#[test]
fn an_item_from_a_snapshot_that_cannot_say_has_no_recorded_kit_not_an_empty_one() {
    use crate::service::blueprint_capture::kit_of;
    assert_eq!(
        None,
        kit_of(&host_item(&[], None)),
        "no placement type: exported before nesting was read, so unknown"
    );
    assert_eq!(
        Some(vec![]),
        kit_of(&host_item(&[], Some("OneLevelBased"))),
        "a newer export with no parts has none"
    );
}

#[test]
fn a_cycle_in_a_malformed_kit_does_not_spin() {
    use crate::service::blueprint_capture::kit_of;
    let item = host_item(&[("1", "2", "A", "a"), ("2", "1", "B", "b")], Some("OneLevelBased"));
    assert_eq!(2, kit_of(&item).unwrap().len(), "read, bounded, not hung");
}

#[test]
fn a_pair_carries_where_the_origin_was_read_and_its_offset_from_the_middle() {
    // The element's origin is 300 mm ahead of its middle and 100 mm to its left; it faces +y.
    let layout = [item("a", Some("BED"), (0.0, 0.0))];
    let mut bed = element("e", Some("BED"), (40.0, 0.0));
    bed.facing = Some((0.0, 1.0));
    bed.insertion = Some((40.0 - 100.0, 300.0));
    let a = audit(&layout, &[bed], true, &policy());
    let v = &a.verdicts[0];
    assert_eq!(Some((-60.0, 300.0)), v.seen_mm);
    let o = v.origin_mm.unwrap();
    assert!((o[0] - 300.0).abs() < 1e-9 && (o[1] - 100.0).abs() < 1e-9, "{o:?}");
    // Without an origin or a facing there is no offset to hand on.
    let mut plain = element("e", Some("BED"), (40.0, 0.0));
    plain.facing = None;
    plain.insertion = Some((0.0, 0.0));
    let a = audit(&layout, &[plain], true, &policy());
    assert_eq!(None, a.verdicts[0].origin_mm);
    assert_eq!(Some((0.0, 0.0)), a.verdicts[0].seen_mm, "where it was read is still known");
}

/// A line based pair is compared end by end: the same middle with a shorter line is moved, not in place.
#[test]
fn test_a_line_is_compared_by_its_ends() {
    let on_level = Hosting {
        placement_type: Some("CurveBased".to_string()),
        host_kind: Some("Levels".to_string()),
        face_hosted: false,
    };
    assert_eq!(supported(Some(&on_level)), Support::Yes);
    let mut on_wall = on_level.clone();
    on_wall.host_kind = Some("Walls".to_string());
    assert_eq!(supported(Some(&on_wall)), Support::No(Unsupported::Placement));

    let mut wanted = item("a", Some("RAIL"), (0.0, 0.0));
    wanted.ends = Some([(-100.0, 0.0), (100.0, 0.0)]);
    let mut found = element("1", Some("RAIL"), (0.0, 0.0));
    found.ends = Some([(-100.0, 0.0), (100.0, 0.0)]);
    let same = audit(&[wanted.clone()], &[found.clone()], true, &policy());
    assert_eq!(1, count(&same, VerdictKind::InPlace));
    found.ends = Some([(-40.0, 0.0), (40.0, 0.0)]);
    let shorter = audit(&[wanted], &[found], true, &policy());
    assert_eq!(1, count(&shorter, VerdictKind::Moved));
    assert_eq!(Some(60.0), shorter.verdicts[0].distance_mm);
}

fn gone_item(id: &str, code: &str, why: Gone) -> Layout {
    let mut l = item(id, Some(code), (0.0, 0.0));
    l.gone = Some(why);
    l
}

#[test]
fn an_item_a_task_placed_that_is_gone_is_not_missing_so_an_update_does_not_put_it_back() {
    for (why, kind) in [
        (Gone::RemovedByHand, VerdictKind::RemovedByHand),
        (Gone::MovedOut, VerdictKind::MovedOut),
        (Gone::NotYetSeen, VerdictKind::NotYetSeen),
    ] {
        let layout = [gone_item("a", "BED", why)];
        // Both ways of matching: by place, and by code for a room the blueprint does not fit.
        for judge_location in [true, false] {
            let a = audit(&layout, &[], judge_location, &policy());
            assert_eq!(vec![(kind, Some("a"), None)], kinds(&a), "{why:?}, location judged: {judge_location}");
            assert_eq!(None, a.counts.get(&VerdictKind::Missing), "{why:?}");
        }
    }
}

#[test]
fn a_gone_item_is_missing_again_once_some_element_is_the_item() {
    // Another element of the code now stands in its place: the room has the item, so nothing is gone.
    let layout = [gone_item("a", "BED", Gone::RemovedByHand)];
    let found = [element("1", Some("BED"), (0.0, 0.0))];
    assert_eq!(
        vec![(VerdictKind::InPlace, Some("a"), Some("1"))],
        kinds(&audit(&layout, &found, true, &policy()))
    );
}

#[test]
fn an_absent_element_is_a_deletion_only_when_a_push_taken_after_the_placing_was_read() {
    let placed = "2026-12-09T07:46:24.903951Z";
    assert_eq!(Gone::RemovedByHand, Gone::of(false, placed, Some("2026-12-09T09:00:00.100000Z")));
    // Stamps with different numbers of decimals compare by time, not as text ('Z' sorts after a digit).
    assert_eq!(Gone::NotYetSeen, Gone::of(false, placed, Some("2026-12-09T07:46:24.9Z")));
    assert_eq!(Gone::NotYetSeen, Gone::of(false, placed, Some("2026-12-05T10:14:32.515000Z")));
    assert_eq!(Gone::NotYetSeen, Gone::of(false, placed, None));
    assert_eq!(Gone::NotYetSeen, Gone::of(false, "", Some("2026-12-09T09:00:00Z")));
    // Held by the model in another room: moved out, whatever the stamps say.
    assert_eq!(Gone::MovedOut, Gone::of(true, placed, None));
}

#[test]
fn an_element_a_task_placed_for_an_item_the_layout_no_longer_has_is_retired_and_not_an_extra() {
    let layout = [item("a", Some("GUARD"), (0.0, 0.0))];
    let kept = placed_for(element("1", Some("GUARD"), (0.0, 0.0)), "a");
    let mut dropped = placed_for(element("2", Some("GUARD"), (3000.0, 0.0)), "gone");
    dropped.family_name = Some("Corner guard".to_string());
    let by_hand = element("3", Some("GUARD"), (6000.0, 0.0));
    let a = audit(&layout, &[kept, dropped, by_hand], true, &policy());
    let of = |id: &str| a.verdicts.iter().find(|v| v.element_id.as_deref() == Some(id)).unwrap();
    assert_eq!(VerdictKind::InPlace, of("1").kind);
    assert_eq!((VerdictKind::Retired, Some("gone")), (of("2").kind, of("2").item_id.as_deref()));
    assert_ne!(VerdictKind::Retired, of("3").kind, "an element no task placed is never retired");
    assert_eq!(
        Some("Corner guard"),
        of("2").family_name.as_deref(),
        "a removal is called by its family, not '?'"
    );
}

#[test]
fn nothing_is_retired_in_a_room_the_blueprint_does_not_fit() {
    let dropped = placed_for(element("2", Some("GUARD"), (3000.0, 0.0)), "gone");
    let a = audit(&[], &[dropped], false, &policy());
    assert!(a.verdicts.iter().all(|v| v.kind != VerdictKind::Retired));
}

#[test]
fn a_face_hosted_flag_names_what_the_face_belongs_to() {
    let h = |k: Option<&str>| Hosting {
        placement_type: Some("WorkPlaneBased".into()),
        host_kind: k.map(str::to_string),
        face_hosted: true,
    };
    assert_eq!(Some("Walls".to_string()), face_of(Unsupported::FaceHosted, Some(&h(Some(" Walls ")))));
    assert_eq!(None, face_of(Unsupported::FaceHosted, Some(&h(None))), "the model did not say");
    assert_eq!(
        None,
        face_of(Unsupported::Placement, Some(&h(Some("Walls")))),
        "only a face hosted flag says it"
    );
}
