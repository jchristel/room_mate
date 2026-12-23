//! Settling a deviation: a person looks at one item of an assigned room that differs from the blueprint and says what is
//! to happen to it, **for this room only**. Both answers are the room's existing item overrides (`ItemOverride`), so the
//! audit, the compliance score and an update task all read them with no new rule:
//!
//! - **Keep this position** (`moved`): the room's layout takes the element's place and turn, so the item now matches and
//!   an update leaves it where it stands. Written as a plan-frame nudge and a turn on top of any the room already had,
//!   which is what a drag on the plan writes.
//! - **Leave this item out** (`missing`, `removed_by_hand`, `moved_out`, `not_yet_seen`): the room no longer expects it,
//!   so it stops counting against the score and an update does not add it.
//!
//! **The server works the numbers out from the audit's own placement and the element it paired**, never from figures a
//! page sends, so there is no second placement rule in the viewer. Nothing is written to Revit; the blueprint is
//! untouched, and the room's other overrides stay as they were. Taking either back is the assign view's job (clear the
//! override), where the room's overrides are listed.

use serde::{Deserialize, Serialize};

use super::blueprint_audit::{audit_view, AuditView, VerdictKind};
use super::task_build::blueprint_error;
use super::ServiceError;
use crate::assignments::{self, AssignRequest, Assignment, ItemOverride};
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Keep,
    LeaveOut,
    /// Take back whatever this room did to the item: its override is removed and the blueprint's place applies again.
    Undo,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviationRequest {
    pub action: Action,
    pub item_id: String,
}

/// The override that makes the layout land where the element stands: whatever the room already did to the item, plus the
/// difference between where the layout puts it now and where the element is. `base` is left empty so the server stamps the
/// revision the room is pinned to, which also replaces a nudge that was held as stale.
fn kept(
    item_id: &str,
    existing: Option<&ItemOverride>,
    placed: ((f64, f64), (f64, f64)),
    element: ((f64, f64), (f64, f64)),
) -> ItemOverride {
    let (pc, pf) = placed;
    let (ec, ef) = element;
    let turn = (pf.0 * ef.1 - pf.1 * ef.0).atan2(pf.0 * ef.0 + pf.1 * ef.1).to_degrees();
    let mut o = existing.cloned().unwrap_or_default();
    o.item_id = item_id.to_string();
    o.exclude = false;
    o.dx_mm += (ec.0 - pc.0).round() as i32;
    o.dy_mm += (ec.1 - pc.1).round() as i32;
    o.rotate_deg += turn.round() as i32;
    // Held back from the stale check until it is stamped again, and kept inside one turn.
    o.base = None;
    o.rotate_deg = (o.rotate_deg + 180).rem_euclid(360) - 180;
    o
}

fn left_out(item_id: &str) -> ItemOverride {
    ItemOverride { item_id: item_id.to_string(), exclude: true, ..ItemOverride::default() }
}

/// What the view says about one item: its verdict kind, where the layout puts it, and the element it was paired with.
fn plan(
    view: &AuditView,
    existing: Option<&ItemOverride>,
    item_id: &str,
    action: Action,
) -> Result<ItemOverride, ServiceError> {
    let invalid = |why: &str| ServiceError::Invalid(format!("item {item_id}: {why}"));
    let verdict = view
        .audit
        .audit
        .verdicts
        .iter()
        .find(|v| v.item_id.as_deref() == Some(item_id))
        .ok_or_else(|| {
            invalid("the audit holds no verdict for it; the room may have changed since the page read it")
        })?;
    match action {
        Action::Undo => Err(invalid("an undo has nothing to work out")),
        Action::LeaveOut => match verdict.kind {
            VerdictKind::Missing | VerdictKind::RemovedByHand | VerdictKind::MovedOut | VerdictKind::NotYetSeen => {
                Ok(left_out(item_id))
            }
            _ => Err(invalid("only an item the room does not hold can be left out")),
        },
        Action::Keep => {
            if verdict.kind != VerdictKind::Moved {
                return Err(invalid("only a moved item has a position to keep"));
            }
            let placed = view
                .placements
                .iter()
                .find(|p| p.item_id == item_id)
                .ok_or_else(|| invalid("the blueprint does not place it in this room"))?;
            let element = view
                .room_elements
                .iter()
                .find(|e| Some(&e.id) == verdict.element_id.as_ref())
                .ok_or_else(|| invalid("the element it was paired with is not in the room any more"))?;
            let (Some(ec), Some(ef)) = (element.centre, element.facing.or(Some((placed.facing.x, placed.facing.y))))
            else {
                return Err(invalid("its element has no position to keep"));
            };
            Ok(kept(
                item_id,
                existing,
                ((placed.centre.x, placed.centre.y), (placed.facing.x, placed.facing.y)),
                (ec, ef),
            ))
        }
    }
}

/// Settle one deviation of an assigned room. `Ok(None)` when the project has no such assignment or its room has gone.
pub fn settle(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment_id: &str,
    request: &DeviationRequest,
) -> Result<Option<Assignment>, ServiceError> {
    let a = match assignments::list_raw(projects_dir, project) {
        Ok(all) => all.into_iter().find(|a| a.id == assignment_id),
        Err(e) => return Err(blueprint_error(e)),
    };
    let Some(a) = a else {
        return Ok(None);
    };
    let change = if request.action == Action::Undo {
        if !a.overrides.iter().any(|o| o.item_id == request.item_id) {
            return Err(ServiceError::Invalid(format!(
                "item {}: this room has no change to take back",
                request.item_id
            )));
        }
        None
    } else {
        let Some(view) = audit_view(state, projects_dir, project, assignment_id)? else {
            return Ok(None);
        };
        Some(plan(
            &view,
            a.overrides.iter().find(|o| o.item_id == request.item_id),
            &request.item_id,
            request.action,
        )?)
    };
    let mut overrides: Vec<ItemOverride> =
        a.overrides.iter().filter(|o| o.item_id != request.item_id).cloned().collect();
    overrides.extend(change);
    let saved = assignments::assign(
        projects_dir,
        project,
        AssignRequest {
            blueprint_id: a.blueprint_id.clone(),
            revision: Some(a.revision),
            room: a.room.clone(),
            room_name: a.room_name.clone(),
            mapping: a.mapping.clone(),
            overrides: Some(overrides),
            additions: None,
            note: a.note.clone(),
        },
    )
    .map_err(blueprint_error)?;
    Ok(Some(saved))
}

/// One thing this room does differently from the blueprint, for the list that lets a person take it back.
#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub item_id: String,
    /// The blueprint item's type, or empty when the revision no longer has the item.
    pub type_name: String,
    /// `left_out`, or `moved` (a nudge or a turn).
    pub kind: &'static str,
}

/// The room's item overrides in words a page can list. An item left out is not drawn, so this is the only way a person
/// finds it again to take the change back.
pub fn changes(projects_dir: &std::path::Path, project: &str, assignment: &Assignment) -> Vec<Change> {
    let blueprint = crate::blueprints::load(projects_dir, project, &assignment.blueprint_id).ok();
    let items = blueprint.as_ref().and_then(|b| b.revision(assignment.revision)).map(|r| &r.content.items);
    assignment
        .overrides
        .iter()
        .map(|o| Change {
            item_id: o.item_id.clone(),
            type_name: items
                .and_then(|i| i.iter().find(|x| x.id == o.item_id))
                .map(|x| x.type_name.clone())
                .unwrap_or_default(),
            kind: if o.exclude { "left_out" } else { "moved" },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeping_a_position_adds_the_difference_to_what_the_room_already_did() {
        let before = ItemOverride {
            item_id: "a".into(),
            dx_mm: 100,
            rotate_deg: 10,
            base: Some("old".into()),
            ..Default::default()
        };
        let o = kept("a", Some(&before), ((0.0, 0.0), (1.0, 0.0)), ((300.0, -50.0), (0.0, 1.0)));
        assert_eq!((400, -50, 100), (o.dx_mm, o.dy_mm, o.rotate_deg));
        assert_eq!(None, o.base, "stamped again on save, so a held nudge is replaced");
        assert!(!o.exclude);
        assert_eq!("a", o.item_id);
        assert_eq!(
            "b",
            kept("b", None, ((0.0, 0.0), (1.0, 0.0)), ((5.0, 0.0), (1.0, 0.0))).item_id,
            "a new override names its item"
        );
    }

    #[test]
    fn a_turn_past_half_a_circle_is_kept_the_short_way_round() {
        let before = ItemOverride { item_id: "a".into(), rotate_deg: 170, ..Default::default() };
        let o = kept("a", Some(&before), ((0.0, 0.0), (1.0, 0.0)), ((0.0, 0.0), (0.0, 1.0)));
        assert_eq!(-100, o.rotate_deg);
    }

    #[test]
    fn leaving_an_item_out_is_an_exclude_and_nothing_else() {
        let o = left_out("a");
        assert!(o.exclude && !o.moves());
    }
}
