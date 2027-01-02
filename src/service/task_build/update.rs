//! The update task: what the audit found different in a placed room, turned into adds, moves and removals
//! (`update_from_assignment`).

use super::*;

/// What a person sets on an update task.
#[derive(Debug, Clone)]
pub struct UpdateParams {
    pub phase: String,
    pub mode: UpdateMode,
    /// Report the difference and write nothing: the default, for the reason given in the plan
    /// (decision 13).
    pub dry_run: bool,
    /// Act on these layout items only. Empty: on every item the update finds. **Naming an item is how a person puts one back
    /// that was taken out by hand** (`removed_by_hand`, Items mode): never done for an item that is not named, because
    /// re-adding it silently would undo what looks like a decision.
    pub only_items: Vec<String>,
}

/// An update task for one assignment: what the room needs to look like the blueprint as the resolver places it now,
/// worked out HERE and not in the session. The room is audited (`blueprint_audit`: by code, then by place) and the task
/// holds only what the audit found to do, each with its action: a `missing` item is an `add`, a `moved` element is a
/// `move` of that element. In `Locations` mode only the moves. Everything else the audit found (an extra, a surplus, a
/// foreign element, a different type, a different kit) is not acted on, and is a finding saying how many.
///
/// Refused, naming why: a room the blueprint does not fit (nothing is placed to compare with), and a nudge held
/// against a recipe the revision moved (a person decides it in the assign view first).
pub(super) enum Removal {
    /// Not this kind of update's business.
    Skip,
    /// Wanted, but the server did not read where the element stood, so nothing is asked of the session.
    Report,
    Remove(Box<TaskItem>),
}

/// A retired element's removal. Items mode only, and only an element the record says a task placed, read where it stood at
/// the last push: the session deletes it only if it is still there and still the same element.
pub(super) fn removal_of(
    verdict: &crate::service::blueprint_audit::Verdict,
    item_id: &str,
    mode: UpdateMode,
    to_model: &super::ToModel,
) -> Removal {
    if mode != UpdateMode::Items {
        return Removal::Skip;
    }
    let (Some(element_id), Some(seen)) = (verdict.element_id.clone(), verdict.seen_mm) else {
        return Removal::Report;
    };
    Removal::Remove(Box::new(removal_item(item_id, verdict, element_id, to_model.point(seen))))
}

/// What a removal carries: which element, where it stood when the server read it, and what it was called. **Nothing about
/// a place to put it**: the item is no longer in the layout, so the task item is only a handle for the element.
pub(super) fn removal_item(
    item_id: &str,
    verdict: &crate::service::blueprint_audit::Verdict,
    element_id: String,
    seen: (f64, f64),
) -> TaskItem {
    TaskItem {
        item_id: item_id.to_string(),
        family_name: verdict.family_name.clone(),
        type_name: verdict.type_name.clone(),
        category: String::new(),
        placement_type: crate::service::blueprint_model::ItemClass::Free,
        host: None,
        x_mm: seen.0,
        y_mm: seen.1,
        origin_mm: None,
        host_face: None,
        unplaced: None,
        line: None,
        mirrored: None,
        parameters: Vec::new(),
        facing_x: 1.0,
        facing_y: 0.0,
        size_mm: [0.0, 0.0],
        properties: Vec::new(),
        type_properties: Vec::new(),
        action: Some(ItemAction::Remove),
        element_id: Some(element_id),
        unique_id: verdict.unique_id.clone(),
        seen_x_mm: Some(seen.0),
        seen_y_mm: Some(seen.1),
        reach_mm: None,
    }
}

/// The removal of a retyped item's old element, then the item as the blueprint now has it, as an add. `None` where the
/// old element cannot be removed (not Items mode, or not read where it stood) or the item is not placed: adding the new
/// one beside the old is never asked.
pub(super) fn replacement_of(
    verdict: &crate::service::blueprint_audit::Verdict,
    item_id: &str,
    mode: UpdateMode,
    to_model: &super::ToModel,
    placed: &[TaskItem],
) -> Option<[TaskItem; 2]> {
    let mut item = placed.iter().find(|i| i.item_id == item_id)?.clone();
    let Removal::Remove(old) = removal_of(verdict, item_id, mode, to_model) else {
        return None;
    };
    item.action = Some(ItemAction::Add);
    Some([*old, item])
}

/// Say which element a move step moves, and where it stood when the server read it.
pub(super) fn aim_move(
    item: &mut TaskItem,
    verdict: &crate::service::blueprint_audit::Verdict,
    to_model: &super::ToModel,
    near_tolerance_mm: f64,
) {
    use crate::service::blueprint_audit::PairedBy;
    item.element_id = verdict.element_id.clone();
    item.unique_id = verdict.unique_id.clone();
    // The origin offset is the family's, so the element's own (measured) is the truest; the blueprint's is the
    // fallback. Either way the item's MIDDLE stays where the resolver put it.
    if let Some(origin) = verdict.origin_mm {
        with_origin(item, Some(origin));
    }
    // Where the element's origin was when the server read it: the session moves it only if it is still there.
    if let Some(seen) = verdict.seen_mm {
        let (sx, sy) = to_model.point(seen);
        item.seen_x_mm = Some(sx);
        item.seen_y_mm = Some(sy);
    } else {
        // Nothing to compare with, so the old rule: a pair made by place within the near tolerance of its place;
        // a pair made by count has no limit (the count named it and the `UniqueId` still guards it).
        item.reach_mm = match verdict.paired_by {
            Some(PairedBy::Count | PairedBy::Ledger | PairedBy::SourceId) => None,
            None => Some(near_tolerance_mm),
        };
    }
}

/// What an update does about one verdict: `Ok(action)`, or `Err(true)` when it is only reported, `Err(false)` when it is
/// nothing to do. An item a person removed by hand is added again only when this update was asked to.
pub(super) fn update_action(
    kind: crate::service::blueprint_audit::VerdictKind,
    item_id: &str,
    params: &UpdateParams,
) -> Result<ItemAction, bool> {
    let items = params.mode == UpdateMode::Items;
    use crate::service::blueprint_audit::VerdictKind as K;
    match kind {
        K::Missing if items => Ok(ItemAction::Add),
        K::RemovedByHand if items && params.only_items.iter().any(|i| i == item_id) => Ok(ItemAction::Add),
        K::Moved => Ok(ItemAction::Move),
        K::Missing | K::InPlace | K::PresentByCode | K::NoCode | K::UnsupportedHost => Err(false),
        _ => Err(true),
    }
}

pub fn update_from_assignment(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment: &Assignment,
    params: &UpdateParams,
) -> Result<NewTask, ServiceError> {
    use crate::service::blueprint_audit::{audit_assignment, PairedBy, RoomState, VerdictKind};
    let populate = PopulateParams {
        phase: params.phase.clone(),
        overwrite_layout: false,
        create_rls: false,
        overwrite_rls: false,
    };
    let mut new = populate_from_assignment(state, projects_dir, project, assignment, &populate)?;
    if new
        .findings
        .iter()
        .any(|f| f.get("kind").and_then(Value::as_str) == Some("override_stale"))
    {
        return refuse(
            "a nudge is held against a recipe this revision moved: keep or drop it in the assign view first",
        );
    }
    let Some(audited) = audit_assignment(state, projects_dir, project, &assignment.id)? else {
        return refuse("the room is not in the model any more");
    };
    if audited.audit.state == RoomState::CannotJudge {
        return refuse(format!(
            "the blueprint does not fit the room ({:?}), so there is nothing to compare: map its edges by hand in the assign view first",
            audited.fit
        ));
    }

    let to_model = project_to_model(state, project, &assignment.room.model_id)?;
    let (mut acted, mut reported) = (0usize, 0usize);
    let mut items = Vec::new();
    for verdict in &audited.audit.verdicts {
        let Some(item_id) = verdict.item_id.as_deref() else {
            if matches!(verdict.kind, VerdictKind::Extra | VerdictKind::Surplus | VerdictKind::Foreign) {
                reported += 1;
            }
            continue;
        };
        // A one-item update (`only_items`) leaves everything else the audit found for a later one.
        if !params.only_items.is_empty() && !params.only_items.iter().any(|i| i == item_id) {
            continue;
        }
        if verdict.kind == VerdictKind::Retired {
            let removal = removal_of(verdict, item_id, params.mode, &to_model);
            reported += usize::from(matches!(removal, Removal::Report));
            if let Removal::Remove(item) = removal {
                items.push(*item);
                acted += 1;
            }
            continue;
        }
        // The blueprint changed the item's type: the element a task placed for it is removed and the new type added.
        if verdict.kind == VerdictKind::Substituted && verdict.paired_by == Some(PairedBy::Ledger) {
            match replacement_of(verdict, item_id, params.mode, &to_model, &new.items) {
                Some(pair) => {
                    acted += pair.len();
                    items.extend(pair);
                }
                None => reported += 1,
            }
            continue;
        }
        let action = match update_action(verdict.kind, item_id, params) {
            Ok(action) => action,
            Err(is_report) => {
                reported += usize::from(is_report);
                continue;
            }
        };
        let Some(mut item) = new.items.iter().find(|i| i.item_id == item_id).cloned() else {
            continue;
        };
        item.action = Some(action);
        if action == ItemAction::Move {
            aim_move(&mut item, verdict, &to_model, audited.audit.near_tolerance_mm);
        }
        acted += 1;
        items.push(item);
    }
    new.items = items;
    new.findings
        .retain(|f| !matches!(f.get("kind").and_then(Value::as_str), Some("origin_unknown" | "mirror_unknown")));
    new.findings.extend(origin_finding(&new.items));
    new.findings.extend(mirror_finding(&new.items));
    new.findings.extend(moved_mirror_finding(&audited.audit.verdicts));
    if reported > 0 {
        new.findings.push(finding(
            "not_acted_on",
            format!(
                "{reported} thing(s) differ in ways this update does not act on (extra, surplus or foreign elements, a different type, kit or mirroring): they need a record of what Revit placed"
            ),
        ));
    }
    if acted == 0 {
        return refuse("the room already looks like the blueprint: there is nothing to add, move or remove");
    }
    new.kind = TaskKind::UpdateRoom;
    new.update_mode = Some(params.mode);
    new.dry_run = params.dry_run;
    Ok(new)
}
