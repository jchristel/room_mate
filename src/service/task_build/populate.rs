//! The populate and update tasks: a blueprint's layout as the resolver places it now, for one assignment (`populate_from_assignment`,
//! `update_from_assignment`). The shared vocabulary (findings, room facts, tag rules) is in `mod.rs`.

use super::*;

/// What a person sets on a populate task.
#[derive(Debug, Clone)]
pub struct PopulateParams {
    pub phase: String,
    pub overwrite_layout: bool,
    pub create_rls: bool,
    pub overwrite_rls: bool,
}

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

/// The blueprint's sheets: the library sheets bound to it (plan decision 27), as they are now.
/// Empty when the task makes no sheets; a task that does and finds none is refused.
pub(super) fn bound_sheets(
    projects_dir: &std::path::Path,
    project: &str,
    blueprint: &str,
    create_rls: bool,
) -> Result<Vec<BlueprintSheet>, ServiceError> {
    if !create_rls {
        return Ok(Vec::new());
    }
    let bound: Vec<BlueprintSheet> = match sheets::bound_to(projects_dir, project, blueprint) {
        Ok(records) => records.iter().map(sheet_for_rules).collect(),
        Err(SheetError::Internal(e)) => return Err(ServiceError::Internal(e)),
        Err(e) => return refuse(format!("the sheet library cannot be read: {e:?}")),
    };
    if bound.is_empty() {
        return refuse(
            "no room layout sheet is bound to the blueprint, so sheets cannot be created from it (turn off create RLS, or push the blueprint from Revit with its sheets)",
        );
    }
    Ok(bound)
}

/// Where a family's origin goes when the middle of its footprint is at `centre` and it faces `facing`: the middle plus the
/// offset (along the facing, then to its left) turned to the facing. No offset recorded: the middle itself.
fn origin_point(centre: (f64, f64), facing: (f64, f64), origin: Option<[f64; 2]>) -> (f64, f64) {
    let Some([along, left]) = origin else {
        return centre;
    };
    (
        centre.0 + along * facing.0 - left * facing.1,
        centre.1 + along * facing.1 + left * facing.0,
    )
}

/// Give an item a different origin offset, keeping the middle of its footprint where it is.
fn with_origin(item: &mut TaskItem, origin: Option<[f64; 2]>) {
    let facing = (item.facing_x, item.facing_y);
    let before = origin_point((0.0, 0.0), facing, item.origin_mm);
    let after = origin_point((0.0, 0.0), facing, origin);
    item.x_mm += after.0 - before.0;
    item.y_mm += after.1 - before.1;
    item.origin_mm = origin;
}

/// One placement as the task's item, in the target model's frame (the resolver answers in the project's).
fn task_item(
    p: &super::super::blueprint_resolve::Placed,
    source: &super::super::blueprint_model::BlueprintItem,
    to_model: &ToModel,
    ticked: &[roommate_shared::settings::FamilyParameters],
) -> TaskItem {
    let centre = to_model.point((p.centre.x, p.centre.y));
    let (facing_x, facing_y) = to_model.direction((p.facing.x, p.facing.y));
    // The resolver places the middle of the footprint; Revit places the family's origin. For a socket they are one point,
    // for a bed or a desk they are a metre apart.
    let (x_mm, y_mm) = origin_point(centre, (facing_x, facing_y), source.origin_mm);
    TaskItem {
        item_id: p.item_id.clone(),
        family_name: source.family_name.clone(),
        type_name: p.type_name.clone(),
        category: p.category.clone(),
        placement_type: p.class,
        host: source.properties.iter().find(|q| q.name == "Host").map(|q| q.value.clone()),
        x_mm,
        y_mm,
        origin_mm: source.origin_mm,
        host_face: super::super::hosted_face::host_face_of(
            source.hosting.as_ref(),
            &source.properties,
            source.measured_height_mm(),
        )
        .or_else(|| super::super::hosted_face::line_host_face_of(source.hosting.as_ref(), source.measured_height_mm())),
        unplaced: super::super::hosted_face::unplaced(
            source.hosting.as_ref(),
            &source.properties,
            source.measured_height_mm(),
        ),
        line: p.ends.map(|[a, b]| {
            let (start_x_mm, start_y_mm) = to_model.point((a.x, a.y));
            let (end_x_mm, end_y_mm) = to_model.point((b.x, b.y));
            crate::tasks::TaskLine { start_x_mm, start_y_mm, end_x_mm, end_y_mm }
        }),
        mirrored: source.mirrored,
        parameters: super::super::blueprint_parameters::ticked_values(
            &source.properties,
            source.family_name.as_deref(),
            ticked,
        ),
        facing_x,
        facing_y,
        size_mm: p.size_mm,
        properties: source.properties.clone(),
        type_properties: source.type_properties.clone(),
        action: None,
        element_id: None,
        unique_id: None,
        seen_x_mm: None,
        seen_y_mm: None,
        reach_mm: None,
    }
}

/// The finding for items placed by the middle of their footprint because no origin offset is recorded for them.
fn origin_finding(items: &[TaskItem]) -> Option<Value> {
    // A removal places nothing, so where an origin would have gone is no question for it.
    let unknown = items
        .iter()
        .filter(|i| i.origin_mm.is_none() && i.action != Some(ItemAction::Remove))
        .count();
    (unknown > 0).then(|| {
        finding(
            "origin_unknown",
            format!(
                "{unknown} item(s) are placed by the middle of their footprint because the blueprint does not record where each family's origin is: one whose origin is not its middle (a bed, a desk) lands off by that offset. Push the blueprint from Revit again"
            ),
        )
    })
}

/// The finding for ceiling items the room has no ceiling at the height of, and for the check not being possible. A ceiling item
/// goes only on a ceiling at its recorded height (`service::hosted_face`), so the task says before it is applied which will be
/// left out. Nothing is read when no item hangs from a ceiling.
fn ceiling_finding(
    state: &AppState,
    project: &str,
    room: &RoomRef,
    items: &[TaskItem],
) -> Result<Option<Value>, ServiceError> {
    use super::super::hosted_face::{has_ceiling_at, room_ceiling_heights, FaceKind};
    let hung: Vec<(&TaskItem, f64)> = items
        .iter()
        .filter_map(|i| i.host_face.filter(|f| f.kind == FaceKind::Ceiling).map(|f| (i, f.height_mm)))
        .collect();
    if hung.is_empty() {
        return Ok(None);
    }
    let Some(heights) = room_ceiling_heights(state, project, room)? else {
        return Ok(Some(finding(
            "ceiling_unchecked",
            format!(
                "{} item(s) hang from a ceiling, and the project has no ceilings pushed to check the room against: each is placed only if the model has a ceiling at its height",
                hung.len()
            ),
        )));
    };
    let missing: Vec<String> = hung
        .iter()
        .filter(|(_, h)| !has_ceiling_at(&heights, *h))
        .map(|(i, h)| format!("{} at {h:.0} mm", i.family_name.as_deref().unwrap_or(&i.type_name)))
        .collect();
    Ok((!missing.is_empty()).then(|| {
        let have = if heights.is_empty() {
            "has no ceiling".to_string()
        } else {
            format!("has ceilings at {} mm", heights.iter().map(|h| format!("{h:.0}")).collect::<Vec<_>>().join(", "))
        };
        finding(
            "no_ceiling_at_height",
            format!(
                "the room {have}, so {} ceiling item(s) will not be placed (an item goes only on a ceiling at its height, never the nearest): {}",
                missing.len(),
                missing.join("; ")
            ),
        )
    }))
}

/// The finding for items whose handedness the blueprint does not record.
fn mirror_finding(items: &[TaskItem]) -> Option<Value> {
    let unknown = items
        .iter()
        .filter(|i| i.mirrored.is_none() && !matches!(i.action, Some(ItemAction::Move | ItemAction::Remove)))
        .count();
    (unknown > 0).then(|| {
        finding(
            "mirror_unknown",
            format!(
                "{unknown} item(s) are placed as their family comes because the blueprint does not record whether they were mirrored: a mirrored one can land in another room. Push the FF&E and the blueprint from Revit again"
            ),
        )
    })
}

/// The finding for moved pairs that are also mirrored the other way: the update moves them and leaves that.
fn moved_mirror_finding(verdicts: &[crate::service::blueprint_audit::Verdict]) -> Option<Value> {
    use crate::service::blueprint_audit::VerdictKind;
    let count = verdicts.iter().filter(|v| v.kind == VerdictKind::Moved && v.mirror_differs).count();
    (count > 0).then(|| {
        finding(
            "mirror_not_fixed",
            format!("{count} item(s) to be moved are mirrored the other way from the blueprint, which a move does not change"),
        )
    })
}

/// A populate task for one assignment, from the pinned revision and the room as it stands.
pub fn populate_from_assignment(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment: &Assignment,
    params: &PopulateParams,
) -> Result<NewTask, ServiceError> {
    let blueprint = match blueprints::load(projects_dir, project, &assignment.blueprint_id) {
        Ok(b) => b,
        Err(BlueprintError::NotFound(_)) => return refuse("the assignment's blueprint has been deleted"),
        Err(e) => return Err(blueprint_error(e)),
    };
    let Some(revision) = blueprint.revision(assignment.revision) else {
        return refuse(format!("the blueprint has no revision {}", assignment.revision));
    };
    let bound = bound_sheets(projects_dir, project, &blueprint.id, params.create_rls)?;
    let room = RoomRef {
        model_id: assignment.room.model_id.clone(),
        room_id: assignment.room.room_id.clone(),
    };
    let Some(task_room) = room_facts(state, project, &room)? else {
        return refuse("the room is not in the model any more");
    };
    let mapping = edge_map_of(&assignment.mapping);
    let Some((_, resolution)) = resolve_in_room_changes(
        state,
        project,
        &revision.content,
        &room,
        &mapping,
        &assignment.overrides,
        &assignment.additions,
    )?
    else {
        return refuse("the room is not in the model any more");
    };
    let live = revision.content.items.iter().filter(|i| !i.excluded).count();
    if resolution.placements.is_empty() && live > 0 {
        return refuse(format!(
            "nothing would be placed ({:?}): map the blueprint's edges to the room's by hand in the assign view first",
            resolution.fit.kind
        ));
    }

    let to_model = project_to_model(state, project, &room.model_id)?;
    let ticked = state
        .settings()
        .settings_for(project)
        .map(|b| b.blueprint_parameters.clone())
        .unwrap_or_default();
    let items: Vec<TaskItem> = resolution
        .placements
        .iter()
        .filter_map(|p| {
            // A room's addition is a copy: its family and properties are the item it clones.
            let source_id = p.clone_of.as_deref().unwrap_or(&p.item_id);
            let source = revision.content.items.iter().find(|i| i.id == source_id)?;
            Some(task_item(p, source, &to_model, &ticked))
        })
        .collect();
    let mut findings: Vec<Value> = resolution.findings.iter().filter_map(|f| serde_json::to_value(f).ok()).collect();
    findings.extend(origin_finding(&items));
    findings.extend(mirror_finding(&items));
    findings.extend(ceiling_finding(state, project, &room, &items)?);
    if !to_model.is_identity() && to_model.degenerate {
        findings.push(finding(
            "frame_unknown",
            "the model's placement could not be undone, so positions are in the project's plan frame".to_string(),
        ));
    }
    let tag_rules = if params.create_rls {
        item_tag_rules(state, projects_dir, project, &bound, &items, &blueprint.id, &mut findings)
    } else {
        Vec::new()
    };
    Ok(NewTask {
        rls: None,
        rls_set: None,
        kind: TaskKind::PopulateRoom,
        update_mode: None,
        dry_run: false,
        model_id: room.model_id,
        room: task_room,
        phase: params.phase.clone(),
        overwrite_layout: params.overwrite_layout,
        create_rls: params.create_rls,
        overwrite_rls: params.overwrite_rls,
        blueprint: Some(BlueprintRef {
            id: blueprint.id.clone(),
            name: blueprint.name.clone(),
            revision: revision.number,
        }),
        library_sheet_id: None,
        items,
        sheets: bound,
        tag_rules: tag_rules.iter().map(TaskRule::from).collect(),
        findings,
    })
}

/// An update task for one assignment: what the room needs to look like the blueprint as the resolver places it now,
/// worked out HERE and not in the session. The room is audited (`blueprint_audit`: by code, then by place) and the task
/// holds only what the audit found to do, each with its action: a `missing` item is an `add`, a `moved` element is a
/// `move` of that element. In `Locations` mode only the moves. Everything else the audit found (an extra, a surplus, a
/// foreign element, a different type, a different kit) is not acted on, and is a finding saying how many.
///
/// Refused, naming why: a room the blueprint does not fit (nothing is placed to compare with), and a nudge held
/// against a recipe the revision moved (a person decides it in the assign view first).
enum Removal {
    /// Not this kind of update's business.
    Skip,
    /// Wanted, but the server did not read where the element stood, so nothing is asked of the session.
    Report,
    Remove(Box<TaskItem>),
}

/// A retired element's removal. Items mode only, and only an element the record says a task placed, read where it stood at
/// the last push: the session deletes it only if it is still there and still the same element.
fn removal_of(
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
fn removal_item(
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
fn replacement_of(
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
fn aim_move(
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
fn update_action(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn params(only: &[&str], mode: UpdateMode) -> UpdateParams {
        UpdateParams {
            phase: String::new(),
            mode,
            dry_run: false,
            only_items: only.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// What a person took out by hand is put back only when the update names that item, and only in Items mode.
    #[test]
    fn an_item_removed_by_hand_is_added_only_when_named() {
        use crate::service::blueprint_audit::VerdictKind::{Moved, RemovedByHand};
        assert_eq!(Err(true), update_action(RemovedByHand, "a", &params(&[], UpdateMode::Items)));
        assert_eq!(Err(true), update_action(RemovedByHand, "a", &params(&["b"], UpdateMode::Items)));
        assert_eq!(Ok(ItemAction::Add), update_action(RemovedByHand, "a", &params(&["a"], UpdateMode::Items)));
        assert_eq!(Err(true), update_action(RemovedByHand, "a", &params(&["a"], UpdateMode::Locations)));
        assert_eq!(Ok(ItemAction::Move), update_action(Moved, "a", &params(&[], UpdateMode::Locations)));
    }

    fn item_at(x: f64, y: f64, facing: (f64, f64), origin: Option<[f64; 2]>) -> TaskItem {
        TaskItem {
            item_id: "i".into(),
            family_name: None,
            type_name: "T".into(),
            category: "Furniture".into(),
            placement_type: crate::service::blueprint_model::ItemClass::Free,
            host: None,
            x_mm: x,
            y_mm: y,
            origin_mm: origin,
            mirrored: None,
            host_face: None,
            unplaced: None,
            line: None,
            parameters: vec![],
            facing_x: facing.0,
            facing_y: facing.1,
            size_mm: [1000.0, 500.0],
            properties: vec![],
            type_properties: vec![],
            action: None,
            element_id: None,
            unique_id: None,
            seen_x_mm: None,
            seen_y_mm: None,
            reach_mm: None,
        }
    }

    #[test]
    fn test_the_origin_is_the_middle_plus_the_offset_turned_to_the_facing() {
        // 300 ahead and 100 to the left of the middle.
        let o = Some([300.0, 100.0]);
        let (x, y) = origin_point((1000.0, 2000.0), (1.0, 0.0), o);
        assert!((x - 1300.0).abs() < 1e-9 && (y - 2100.0).abs() < 1e-9, "{x} {y}");
        // Facing +y: ahead is +y, left is -x.
        let (x, y) = origin_point((1000.0, 2000.0), (0.0, 1.0), o);
        assert!((x - 900.0).abs() < 1e-9 && (y - 2300.0).abs() < 1e-9, "{x} {y}");
        assert_eq!(
            (1000.0, 2000.0),
            origin_point((1000.0, 2000.0), (0.0, 1.0), None),
            "no offset: the middle"
        );
    }

    #[test]
    fn test_changing_the_offset_keeps_the_middle_where_it_was() {
        // The bed of BED 01: the middle goes to (9028, 3277), the family's origin is 460 behind and 950 to the left.
        let mut it = item_at(9028.0, 3277.0, (1.0, 0.0), None);
        with_origin(&mut it, Some([-460.0, 950.0]));
        assert!(
            (it.x_mm - 8568.0).abs() < 1e-9 && (it.y_mm - 4227.0).abs() < 1e-9,
            "{} {}",
            it.x_mm,
            it.y_mm
        );
        // Back to no offset: the middle again.
        with_origin(&mut it, None);
        assert!((it.x_mm - 9028.0).abs() < 1e-9 && (it.y_mm - 3277.0).abs() < 1e-9);
        // A turned item: the same offset lands elsewhere, and the middle is still the middle.
        let mut turned = item_at(0.0, 0.0, (0.0, 1.0), None);
        with_origin(&mut turned, Some([100.0, 0.0]));
        assert!((turned.x_mm).abs() < 1e-9 && (turned.y_mm - 100.0).abs() < 1e-9);
    }

    #[test]
    fn test_items_without_an_offset_are_counted_in_a_finding() {
        let with = item_at(0.0, 0.0, (1.0, 0.0), Some([0.0, 0.0]));
        let without = item_at(0.0, 0.0, (1.0, 0.0), None);
        assert!(
            origin_finding(std::slice::from_ref(&with)).is_none(),
            "an offset of zero is a recorded offset"
        );
        let f = origin_finding(&[with, without.clone(), without]).unwrap();
        assert_eq!(f["kind"], "origin_unknown");
        assert!(f["message"].as_str().unwrap().starts_with("2 item(s)"), "{f}");
    }
}
