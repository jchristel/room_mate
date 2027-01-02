use roommate_shared::settings::BlueprintAuditPolicy;

use super::*;
use crate::service::blueprint_geometry::Pt;
use crate::service::blueprint_model::{Hosting, ItemClass};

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
        placed_code: None,
        source_item: None,
        ring: None,
        type_properties: None,
    }
}

fn placed_for(mut e: Element, item: &str) -> Element {
    e.placed_item = Some(item.to_string());
    e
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

fn gone_item(id: &str, code: &str, why: Gone) -> Layout {
    let mut l = item(id, Some(code), (0.0, 0.0));
    l.gone = Some(why);
    l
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
fn an_element_still_of_the_type_it_was_placed_with_is_the_item_the_blueprint_retyped() {
    let layout = [item("a", Some("DISPENSER-B"), (0.0, 0.0))];
    let mut placed = placed_for(element("1", Some("DISPENSER-A"), (900.0, 0.0)), "a");
    placed.placed_code = Some("DISPENSER-A".to_string());
    let a = audit(&layout, std::slice::from_ref(&placed), true, &policy());
    assert_eq!(vec![(VerdictKind::Substituted, Some("a"), Some("1"))], kinds(&a));
    assert_eq!(Some(PairedBy::Ledger), a.verdicts[0].paired_by);

    // A person changed the type in the room: the element is no longer what was placed, so it is not replaced.
    placed.placed_code = Some("DISPENSER-C".to_string());
    let a = audit(&layout, &[placed], true, &policy());
    assert!(a.verdicts.iter().all(|v| v.paired_by != Some(PairedBy::Ledger)), "{:?}", kinds(&a));
}

#[test]
fn nothing_is_retired_in_a_room_the_blueprint_does_not_fit() {
    let dropped = placed_for(element("2", Some("GUARD"), (3000.0, 0.0)), "gone");
    let a = audit(&[], &[dropped], false, &policy());
    assert!(a.verdicts.iter().all(|v| v.kind != VerdictKind::Retired));
}

#[test]
fn a_placed_element_with_no_room_is_the_rooms_only_where_its_item_goes() {
    let places = [("a", (1000.0, 2000.0))];
    let at = |centre, item| super::reads::stands_at(centre, item, &places, 50.0);
    assert!(at(Some((1030.0, 2040.0)), "a"), "50 mm off is still there");
    assert!(!at(Some((1400.0, 2000.0)), "a"), "dragged away");
    assert!(!at(Some((1000.0, 2000.0)), "b"), "another item's place");
    assert!(!at(None, "a"), "no position to judge");
    assert!(
        !super::reads::stands_at(Some((1000.0, 2000.0)), "a", &[], 50.0),
        "a room not judged by place"
    );
}
