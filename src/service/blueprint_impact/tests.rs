use super::*;

/// The only things planned are the two that remove nothing: a layout item nothing is (`add`) and the right element
/// a little out of place (`move`).
#[test]
fn test_only_a_missing_item_and_a_moved_element_are_planned_for_action() {
    use VerdictKind::*;
    assert_eq!(action_of(Missing), Some(Action::Add));
    assert_eq!(action_of(Moved), Some(Action::Move));
    for kind in [Extra, Surplus, Foreign, Substituted, KitDiffers] {
        assert_eq!(action_of(kind), Some(Action::Report), "{kind:?} is looked at, never acted on");
    }
    for kind in [InPlace, PresentByCode, NoCode, UnsupportedHost] {
        assert_eq!(action_of(kind), None, "{kind:?} asks for nothing");
    }
}

/// A room is listed worst first, so a person reads what needs them before what is done.
#[test]
fn test_rooms_sort_with_what_needs_a_person_first() {
    assert!(RoomStatus::Error < RoomStatus::CannotJudge);
    assert!(RoomStatus::CannotJudge < RoomStatus::NeedsDecision);
    assert!(RoomStatus::NeedsDecision < RoomStatus::Changes);
    assert!(RoomStatus::Changes < RoomStatus::NoChange);
}

fn planned(
    action: Action,
    kind: VerdictKind,
    item: Option<&str>,
    element: Option<&str>,
    at: Option<(f64, f64)>,
) -> PlannedAction {
    PlannedAction {
        action,
        replaced_by: None,
        replaces: None,
        verdict: Verdict {
            kind,
            item_id: item.map(str::to_string),
            element_id: element.map(str::to_string),
            unique_id: None,
            code: None,
            type_name: String::new(),
            family_name: None,
            distance_mm: None,
            turn_deg: None,
            side: None,
            unsupported: None,
            host_kind: None,
            kit: None,
            mirror_differs: false,
            parameters_differ: Vec::new(),
            kit_diff: None,
            paired_by: None,
            seen_mm: None,
            at_mm: at,
            origin_mm: None,
        },
    }
}

/// A type change reads as a retired element and a new item in the same spot: one replace for a person, never a pairing
/// with an add that is somewhere else, and one add is taken by one removal only.
#[test]
fn test_a_removal_and_the_add_standing_in_its_place_are_paired_as_one_replace() {
    let mut plan = vec![
        planned(Action::Remove, VerdictKind::Retired, None, Some("e1"), Some((0.0, 0.0))),
        planned(Action::Add, VerdictKind::Missing, Some("far"), None, Some((3000.0, 0.0))),
        planned(Action::Add, VerdictKind::Missing, Some("near"), None, Some((20.0, 0.0))),
        planned(Action::Remove, VerdictKind::Retired, None, Some("e2"), Some((10.0, 0.0))),
    ];
    pair_replacements(&mut plan, 50.0);
    assert_eq!(Some("near".to_string()), plan[0].replaced_by);
    assert_eq!(Some("e1".to_string()), plan[2].replaces);
    assert_eq!(None, plan[3].replaced_by, "the add is taken once");
    assert_eq!(None, plan[1].replaces, "an add out of reach is not a replace");
}
