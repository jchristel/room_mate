use super::*;

/// The only things planned are the two that remove nothing: a layout item nothing is (`add`) and the right element
/// a little out of place (`move`).
#[test]
fn test_only_a_missing_item_and_a_moved_element_are_planned_for_action() {
    use VerdictKind::*;
    assert_eq!(action_of(Missing, false), Some(Action::Add));
    assert_eq!(action_of(Moved, false), Some(Action::Move));
    for kind in [Extra, Surplus, Foreign, Substituted, KitDiffers] {
        assert_eq!(action_of(kind, false), Some(Action::Report), "{kind:?} is looked at, never acted on");
    }
    for kind in [InPlace, PresentByCode, NoCode, UnsupportedHost] {
        assert_eq!(action_of(kind, false), None, "{kind:?} asks for nothing");
    }
}

/// What a person took out by hand is put back only when this update says so.
#[test]
fn test_an_item_removed_by_hand_is_added_only_when_asked() {
    assert_eq!(action_of(VerdictKind::RemovedByHand, false), Some(Action::Report));
    assert_eq!(action_of(VerdictKind::RemovedByHand, true), Some(Action::Add));
    assert_eq!(
        action_of(VerdictKind::MovedOut, true),
        Some(Action::Report),
        "moving it to another room is not undone"
    );
}

/// A room is listed worst first, so a person reads what needs them before what is done.
#[test]
fn test_rooms_sort_with_what_needs_a_person_first() {
    assert!(RoomStatus::Error < RoomStatus::CannotJudge);
    assert!(RoomStatus::CannotJudge < RoomStatus::NeedsDecision);
    assert!(RoomStatus::NeedsDecision < RoomStatus::Changes);
    assert!(RoomStatus::Changes < RoomStatus::NoChange);
}
