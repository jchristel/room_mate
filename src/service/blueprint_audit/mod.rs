//! The room-state audit: which FF&E in a room is the assigned blueprint's, by code and by place.
//!
//! The resolver answers "where would this blueprint put its items in this room" and reads no existing FF&E.
//! This answers the question beside it: set that layout against what the room actually holds, and say, per
//! element and per item, whether it is **in place**, **moved**, **missing**, **extra**, **surplus**,
//! **foreign**, **substituted**, **mirrored the other way**, or one of the two things nothing is done about (`no_code`,
//! `unsupported_host`). Everything here is a read: it moves, adds and removes nothing.
//!
//! Two axes, judged separately because they fail separately. **Code** (the project's type-code parameter, the
//! same identity the tag rules use) answers "is this the right thing"; **location** answers "is it in the right
//! place". There is deliberately no family-and-type-name fallback: a wrong match here would move or remove a
//! real element.
//!
//! **What a task placed is on record** (`tasks::ledger`): such an element is paired to the item it was placed
//! for, and the room says so (`Tracked`, `Mixed`). A verdict about any other element is an inference from code
//! and place, never a proof.
//!
//! **An item a task placed an element for, with no such element in the room,** is not `missing`: it reads
//! `removed_by_hand`, `moved_out` or `not_yet_seen` (`Gone`), so an update never puts back what a person took out
//! or places a second one before the push that would show the first.
//!
//! A placed element Revit gives **no room** is still judged as this room's while it stands where its item goes
//! (`reads::stands_at`): a corner guard's origin lies inside the wall corner.
//!
//! **What this does NOT judge yet:** `drifted` (a placed element that moved reads `moved`),
//! `retyped_by_hand`, `component_edited` (a nested instance's own properties differ: the blueprint stores no nested
//! instances) and the height check (`height_differs`).
//!
//! The pure part is [`audit`] over [`Layout`] and [`Element`], so it is tested without a server; `reads` makes
//! those from an assignment and the project's FF&E.
//!
//! **Layout of the module** (split from one 950-line file, 2026-12-21; nothing changed in behaviour): `support` is the
//! one rule for which items are judged (`supported`) and why not; `model` is the data in and out (`Layout`, `Element`,
//! `Verdict`, `Audit`); `verdicts` builds each verdict shape; `kit` compares the nested parts of a matched host; `pairing` is the cost
//! assignment and the place, code and substitution passes. Each of those holds its own tests, so a test sits beside the
//! rule it checks; this file is `audit`, which partitions both sides and runs them in order, and `tests.rs` holds what
//! only the whole of it can show (tolerances, hosting, the unfit room, a task's ledger, gone items).

use std::collections::BTreeMap;

use roommate_shared::settings::BlueprintAuditPolicy;

mod kit;
mod model;
mod pairing;
mod reads;
mod support;
mod verdicts;
mod view;
pub use model::*;
pub use reads::{audit_assignment, audit_basis, audit_content, read_ffe, AssignmentAudit};
pub use support::{supported, Support, Unsupported};
pub use view::{audit_view, AuditView};

use pairing::{match_by_code, match_by_place};
use verdicts::{flag, unsupported, verdict_for_element, verdict_for_item};

/// Set a layout against a room's elements.
///
/// `judge_location` is false when the blueprint does not fit the room, so the layout has no positions: the
/// audit then compares by code only and says `cannot_judge`.
pub fn audit(layout: &[Layout], elements: &[Element], judge_location: bool, policy: &BlueprintAuditPolicy) -> Audit {
    let mut verdicts: Vec<Verdict> = Vec::new();
    let mut placement_assumed = 0_usize;
    let mut kit_unknown = 0_usize;

    // Partition both sides. Order matters: an unsupported item is not asked for its code, because its code says
    // nothing the audit may act on.
    let mut items: Vec<&Layout> = Vec::new();
    for l in layout {
        match l.support() {
            Support::No(why) => verdicts.push(unsupported(
                Side::Layout,
                why,
                l.hosting.as_ref(),
                verdict_for_item(VerdictKind::UnsupportedHost, l),
            )),
            support => {
                if support == Support::Assumed {
                    placement_assumed += 1;
                }
                if l.code.is_none() {
                    verdicts.push(flag(
                        VerdictKind::NoCode,
                        Side::Layout,
                        None,
                        verdict_for_item(VerdictKind::NoCode, l),
                    ));
                } else {
                    items.push(l);
                }
            }
        }
    }
    let mut found: Vec<&Element> = Vec::new();
    for e in elements {
        // A task placed it for an item the layout does not have now. Only where positions are judged: a blueprint that
        // does not fit the room has no layout at all, and every element of it would read as retired.
        if judge_location
            && let Some(item_id) = e.placed_item.as_deref()
            && !layout.iter().any(|l| l.id == item_id)
        {
            let mut v = verdict_for_element(VerdictKind::Retired, e);
            v.item_id = Some(item_id.to_string());
            v.seen_mm = e.insertion;
            verdicts.push(v);
            continue;
        }
        match supported(Some(&e.hosting)) {
            Support::No(why) => verdicts.push(unsupported(
                Side::Room,
                why,
                Some(&e.hosting),
                verdict_for_element(VerdictKind::UnsupportedHost, e),
            )),
            _ if e.code.is_none() => {
                verdicts.push(flag(VerdictKind::NoCode, Side::Room, None, verdict_for_element(VerdictKind::NoCode, e)));
            }
            _ => found.push(e),
        }
    }

    let ledgered = elements.iter().filter(|e| e.placed_item.is_some()).count();
    let state = if elements.is_empty() {
        RoomState::Empty
    } else if !judge_location {
        RoomState::CannotJudge
    } else if ledgered == 0 {
        RoomState::Untracked
    } else if ledgered == elements.len() {
        RoomState::Tracked
    } else {
        RoomState::Mixed
    };

    if judge_location {
        retyped(&mut items, &mut found, &mut verdicts);
        match_by_place(&items, &found, policy, &mut verdicts);
        kit_unknown = verdicts.iter().filter(|v| v.kit == Some(KitState::Unknown)).count();
    } else {
        match_by_code(&items, &found, &mut verdicts);
    }

    let mut counts: BTreeMap<VerdictKind, usize> = BTreeMap::new();
    for v in &verdicts {
        *counts.entry(v.kind).or_default() += 1;
    }
    // A stable order, so the same room reads the same: by kind (fine to needs-a-person), then by what it names.
    verdicts.sort_by(|a, b| {
        (a.kind, a.item_id.as_deref(), a.element_id.as_deref()).cmp(&(
            b.kind,
            b.item_id.as_deref(),
            b.element_id.as_deref(),
        ))
    });
    Audit {
        state,
        place_tolerance_mm: policy.place_tolerance_mm,
        near_tolerance_mm: policy.near_tolerance_mm,
        turn_tolerance_deg: policy.turn_tolerance_deg,
        layout_items: layout.len(),
        elements: elements.len(),
        placement_assumed,
        kit_unknown,
        counts,
        verdicts,
    }
}

/// What a task placed for an item whose type the blueprint has since changed: the element still has the type it was placed
/// with, so it is that item's, wherever it stands, and an update may replace it. A type a person changed is not this (the
/// element no longer has the code it was placed with) and is left to the by-place match.
fn retyped(items: &mut Vec<&Layout>, found: &mut Vec<&Element>, out: &mut Vec<Verdict>) {
    items.retain(|l| {
        let Some(j) = found
            .iter()
            .position(|e| e.placed_item.as_deref() == Some(&l.id) && e.code == e.placed_code && e.code != l.code)
        else {
            return true;
        };
        let e = found.remove(j);
        let mut v = verdict_for_element(VerdictKind::Substituted, e);
        v.item_id = Some(l.id.clone());
        v.paired_by = Some(PairedBy::Ledger);
        v.seen_mm = e.insertion;
        out.push(v);
        false
    });
}

#[cfg(test)]
mod tests;
