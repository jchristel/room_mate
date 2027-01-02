//! The audit of ONE assignment: the layout the resolver gives for the room today, set against what the room
//! holds today. The pure comparison is `super::audit`; this reads the assignment, its pinned revision, the
//! room and the project's FF&E and makes the two lists it compares.

use serde::Serialize;

use super::super::blueprint_capture::{kit_of, loop_mm, properties_of, FT_TO_MM};
use super::super::blueprint_geometry::{centroid, Pt};
use super::super::blueprint_resolve::{resolve_in_room_changes, FitKind, Resolution};
use super::super::items::{assemble_items, FfeResult, ItemScope};
use super::super::rls_tags::type_code_of;
use super::super::room_locator::RoomRef;
use super::super::task_build::{blueprint_error, edge_map_of};
use super::super::ServiceError;
use super::{audit, Audit, Element, Gone, Layout};
use crate::assignments::{self, RoomKey};
use crate::blueprints::{self, BlueprintError};
use crate::service::blueprint_model::{BlueprintItem, Property, RevisionContent};
use crate::state::{AppState, ModelKey};
use crate::tasks::LedgerRow;
use roommate_shared::settings::{BlueprintAuditPolicy, FamilyParameters};

/// One assignment's audit, with what it was measured against.
#[derive(Debug, Clone, Serialize)]
pub struct AssignmentAudit {
    pub assignment_id: String,
    pub blueprint_id: String,
    pub blueprint_name: String,
    /// The revision the assignment pins, which is the layout that was judged.
    pub revision: u32,
    pub room: RoomKey,
    pub room_name: String,
    /// How the blueprint fits the room; `edge_count_differs`, `mirror_image` and `no_fit` leave no positions to
    /// judge and the audit compares by code only.
    pub fit: FitKind,
    /// The project's type-code parameter the codes were read from.
    pub type_code_parameter: String,
    #[serde(flatten)]
    pub audit: Audit,
    /// The room's elements as the audit read them, for the room view; never on the wire from here.
    #[serde(skip)]
    pub elements: Vec<Element>,
}

fn refuse<T>(reason: impl Into<String>) -> Result<T, ServiceError> {
    Err(ServiceError::Invalid(reason.into()))
}

/// The project's type-code parameter and audit tolerances, which every audit is judged by.
///
/// The codes are the project's type-code parameter, the same identity the tag rules use. Without it there is no code
/// to match on, and flagging every item `no_code` would be a wrong answer dressed as a finding.
pub fn audit_basis(state: &AppState, project: &str) -> Result<(String, BlueprintAuditPolicy), ServiceError> {
    let bundle = state.settings();
    let settings = bundle.settings_for(project);
    let parameter = settings.and_then(|b| b.tag_type_code.clone()).filter(|p| !p.trim().is_empty());
    let Some(parameter) = parameter else {
        return refuse(
            "the project names no type-code parameter (tag_type_code in its settings), so there is no code to match elements on",
        );
    };
    Ok((parameter, settings.map(|b| b.blueprint_audit.clone()).unwrap_or_default()))
}

/// Audit one assignment against the revision it pins. `Ok(None)` when the project has no such assignment or its
/// room has gone.
pub fn audit_assignment(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment_id: &str,
) -> Result<Option<AssignmentAudit>, ServiceError> {
    Ok(audit_with_resolution(state, projects_dir, project, assignment_id)?.map(|(audit, _)| audit))
}

/// `audit_assignment` with the resolver's answer beside it, which the room view draws.
pub(super) fn audit_with_resolution(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment_id: &str,
) -> Result<Option<(AssignmentAudit, Resolution)>, ServiceError> {
    let assignment = match assignments::list_raw(projects_dir, project) {
        Ok(all) => all.into_iter().find(|a| a.id == assignment_id),
        Err(e) => return Err(blueprint_error(e)),
    };
    let Some(assignment) = assignment else {
        return Ok(None);
    };
    let (parameter, policy) = audit_basis(state, project)?;
    let blueprint = match blueprints::load(projects_dir, project, &assignment.blueprint_id) {
        Ok(b) => b,
        Err(BlueprintError::NotFound(_)) => return refuse("the assignment's blueprint has been deleted"),
        Err(e) => return Err(blueprint_error(e)),
    };
    let Some(revision) = blueprint.revision(assignment.revision) else {
        return refuse(format!("the blueprint has no revision {}", assignment.revision));
    };
    let ffe = read_ffe(state, project)?;
    audit_content(
        state,
        project,
        &assignment,
        &blueprint,
        revision.number,
        &revision.content,
        &parameter,
        &policy,
        &crate::tasks::list_all(projects_dir, project).map_err(|e| ServiceError::Internal(e.into()))?,
        ffe.as_ref(),
    )
}

/// The project's FF&E as every audit reads it, components included whatever `[ffe] nested_components` says (a guard
/// with a nested bracket is one guard, so that setting never changes a verdict). **Read once and handed to each audit**:
/// it is the whole project, so a read that audits every room must not assemble it per room.
pub fn read_ffe(state: &AppState, project: &str) -> Result<Option<FfeResult>, ServiceError> {
    assemble_items(state, &ItemScope { project: Some(project), with_components: true, ..Default::default() })
}

/// Audit an assignment's room against ANY content of its blueprint, with the assignment's own mapping, overrides and
/// additions: the pinned revision for the audit read, a newer or pending one for `blueprint_impact`, which asks what
/// the room would need if the assignment moved there. Also returns the resolver's answer, whose findings (a held
/// nudge, an addition with nothing to copy) belong beside the verdicts.
#[allow(clippy::too_many_arguments)]
pub fn audit_content(
    state: &AppState,
    project: &str,
    assignment: &assignments::Assignment,
    blueprint: &blueprints::Blueprint,
    number: u32,
    content: &RevisionContent,
    parameter: &str,
    policy: &BlueprintAuditPolicy,
    tasks: &[crate::tasks::Task],
    ffe: Option<&FfeResult>,
) -> Result<Option<(AssignmentAudit, Resolution)>, ServiceError> {
    let room = RoomRef {
        model_id: assignment.room.model_id.clone(),
        room_id: assignment.room.room_id.clone(),
    };
    let mapping = edge_map_of(&assignment.mapping);
    // The resolver applies the overrides: an excluded item is not in the layout, a nudged one is where the room wants it.
    let Some((_, resolution)) = resolve_in_room_changes(
        state,
        project,
        content,
        &room,
        &mapping,
        &assignment.overrides,
        &assignment.additions,
    )?
    else {
        return Ok(None);
    };

    let ticked = state
        .settings()
        .settings_for(project)
        .map(|b| b.blueprint_parameters.clone())
        .unwrap_or_default();
    let judge_location = matches!(
        resolution.fit.kind,
        FitKind::Plain | FitKind::Manual | FitKind::Framed | FitKind::Congruent
    );
    let mut layout = layout_of(content, assignment, &resolution, parameter, &ticked, judge_location);

    // What a task of THIS blueprint put here: another blueprint's item ids mean nothing in this layout.
    let ledger: Vec<LedgerRow> = crate::tasks::ledger(tasks, &room.model_id, &room.room_id)
        .into_iter()
        .filter(|row| row.blueprint_id == blueprint.id)
        .collect();
    let (mut elements, elsewhere) = room_elements(
        ffe,
        &room,
        parameter,
        &ledger,
        &layout,
        judge_location.then_some(policy.place_tolerance_mm),
    );
    for e in &mut elements {
        let row = ledger.iter().find(|row| row.is_element(&e.id, e.unique_id.as_deref()));
        e.placed_item = row.map(|row| row.item_id.clone());
        e.placed_code = row.and_then(|row| {
            let items = &blueprint.revision(row.revision)?.content.items;
            let item = items.iter().find(|i| i.id == row.item_id)?;
            type_code_of(parameter, &item.type_properties, &item.properties)
        });
    }
    mark_source_ids(blueprint, &room, &layout, &mut elements);
    mark_gone(state, project, &room, &ledger, &elsewhere, &elements, &mut layout);
    let audit = AssignmentAudit {
        assignment_id: assignment.id.clone(),
        blueprint_id: blueprint.id.clone(),
        blueprint_name: blueprint.name.clone(),
        revision: number,
        room: assignment.room.clone(),
        room_name: assignment.room_name.clone(),
        fit: resolution.fit.kind,
        type_code_parameter: parameter.to_string(),
        audit: audit(&layout, &elements, judge_location, policy),
        elements,
    };
    Ok(Some((audit, resolution)))
}

/// The items as the audit compares them: where the resolver put them in the room, or, for a room the blueprint does not
/// fit, the items alone.
fn layout_of(
    content: &RevisionContent,
    assignment: &assignments::Assignment,
    resolution: &Resolution,
    parameter: &str,
    ticked: &[FamilyParameters],
    judge_location: bool,
) -> Vec<Layout> {
    // A room's addition is a copy of a blueprint item: its code, kit and hosting are that item's, under its own id.
    let layout_item = |id: String, type_name: String, source: &BlueprintItem, centre: Pt, facing: Pt| Layout {
        ends: None,
        id,
        code: type_code_of(parameter, &source.type_properties, &source.properties),
        type_name,
        family_name: source.family_name.clone(),
        centre,
        facing,
        hosting: source.hosting.clone(),
        class: source.class,
        kit: source.kit.clone(),
        mirrored: source.mirrored,
        parameters: super::super::blueprint_parameters::ticked_values(
            &source.properties,
            source.family_name.as_deref(),
            ticked,
        ),
        gone: None,
    };
    if judge_location {
        resolution
            .placements
            .iter()
            .filter_map(|p| {
                let source_id = p.clone_of.as_deref().unwrap_or(&p.item_id);
                let source = content.items.iter().find(|i| i.id == source_id)?;
                let mut item = layout_item(
                    p.item_id.clone(),
                    p.type_name.clone(),
                    source,
                    (p.centre.x, p.centre.y),
                    (p.facing.x, p.facing.y),
                );
                item.ends = p.ends.map(|[a, b]| [(a.x, a.y), (b.x, b.y)]);
                Some(item)
            })
            .collect()
    } else {
        // The blueprint does not fit the room, so the resolver placed NOTHING and there are no positions. The
        // layout is still the blueprint's items (less the ones it or this room leaves out), which is all a
        // by-code comparison needs; building it from the placements would compare against an empty layout and
        // call every element foreign.
        content
            .items
            .iter()
            .filter(|i| !i.excluded && !assignment.overrides.iter().any(|o| o.exclude && o.item_id == i.id))
            .map(|i| layout_item(i.id.clone(), i.type_name.clone(), i, (0.0, 0.0), (1.0, 0.0)))
            .collect()
    }
}

/// Say, on each layout item a task placed an element for that no element of the room is, what became of it.
fn mark_gone(
    state: &AppState,
    project: &str,
    room: &RoomRef,
    ledger: &[LedgerRow],
    elsewhere: &[bool],
    elements: &[Element],
    layout: &mut [Layout],
) {
    let key = ModelKey { project_id: project.to_string(), model_id: room.model_id.clone() };
    let latest_push = state
        .list_opening_snapshot_ids(crate::storage::SnapshotKind::Ffe, &key)
        .ok()
        .and_then(|ids| ids.last().cloned());
    for (row, elsewhere) in ledger.iter().zip(elsewhere) {
        let in_room = elements.iter().any(|e| row.is_element(&e.id, e.unique_id.as_deref()));
        if let (false, Some(l)) = (in_room, layout.iter_mut().find(|l| l.id == row.item_id)) {
            l.gone = Some(Gone::of(*elsewhere, &row.placed_at, latest_push.as_deref()));
        }
    }
}

/// The room's FF&E as the audit reads it: hosts only. Read with components whatever the project's
/// `[ffe] nested_components` says, and the components dropped here, so that setting never changes a verdict (a
/// guard with a nested bracket is one guard).
///
/// Also says, per `rows` entry, whether the model holds that element in another room: the same read, so no second one.
///
/// An element a task placed that Revit gives **no room** is still this room's while it stands where its item goes
/// (`layout`, within `judged_within_mm`; none in a room not judged by place): the origin of a corner guard lies inside the wall corner, and Revit names a room
/// for it in one orientation and none in another. Moved away from there, or into another room, it is not.
fn room_elements(
    ffe: Option<&FfeResult>,
    room: &RoomRef,
    parameter: &str,
    rows: &[LedgerRow],
    layout: &[Layout],
    judged_within_mm: Option<f64>,
) -> (Vec<Element>, Vec<bool>) {
    let Some(ffe) = ffe else {
        return (Vec::new(), vec![false; rows.len()]);
    };
    let elsewhere = rows
        .iter()
        .map(|row| {
            ffe.ffe.iter().any(|it| {
                !it.is_component
                    && it.model_id == room.model_id
                    && row.is_element(&it.item.id, it.item.unique_id.as_deref())
                    && !it.owner_rooms_qualified.contains(room)
            })
        })
        .collect();
    let no_tier = crate::contract::PropertyMap::new();
    let mut out = Vec::new();
    let places = places_of(layout, judged_within_mm.is_some());
    let tolerance_mm = judged_within_mm.unwrap_or_default();
    let unroomed_in_place = |it: &crate::service::items::ItemResponse| {
        it.model_id == room.model_id
            && it.owner_rooms_qualified.is_empty()
            && rows.iter().any(|row| {
                row.is_element(&it.item.id, it.item.unique_id.as_deref())
                    && stands_at(element_centre(&it.item), &row.item_id, &places, tolerance_mm)
            })
    };
    for it in ffe
        .ffe
        .iter()
        .filter(|it| !it.is_component && (it.owner_rooms_qualified.contains(room) || unroomed_in_place(it)))
    {
        let type_props = it
            .type_properties_ref
            .and_then(|r| ffe.type_property_sets.get(r as usize))
            .map_or(&no_tier, |a| a);
        let instance: Vec<Property> = properties_of(&it.item.properties);
        let type_tier: Vec<Property> = properties_of(type_props);
        out.push(Element {
            id: it.item.id.clone(),
            unique_id: it.item.unique_id.clone(),
            code: type_code_of(parameter, &type_tier, &instance),
            type_name: it.item.type_name.clone(),
            family_name: it.item.family_name.clone(),
            centre: element_centre(&it.item),
            insertion: it.item.insertion_point.as_ref().map(|p| (p.x * FT_TO_MM, p.y * FT_TO_MM)),
            facing: it.item.facing.as_ref().map(|f| (f.x, f.y)),
            ends: it.item.curve.as_ref().map(|c| {
                [
                    (c.start.x * FT_TO_MM, c.start.y * FT_TO_MM),
                    (c.end.x * FT_TO_MM, c.end.y * FT_TO_MM),
                ]
            }),
            hosting: super::super::blueprint_capture::hosting_of(&it.item),
            kit: kit_of(&it.item),
            mirrored: it.item.mirrored,
            ring: it.item.loops.first().map(loop_mm).filter(|r| r.len() >= 3),
            type_properties: (!type_tier.is_empty()).then_some(type_tier),
            properties: (!instance.is_empty()).then_some(instance),
            placed_item: None,
            placed_code: None,
            source_item: None,
        });
    }
    (out, elsewhere)
}

/// Where each item goes, by its id; nowhere when the room cannot be judged by place.
fn places_of(layout: &[Layout], judge_location: bool) -> Vec<(&str, Pt)> {
    let judged = layout.iter().filter(|_| judge_location);
    judged.map(|l| (l.id.as_str(), l.centre)).collect()
}

/// Whether `centre` is where `places` puts the item `item_id`, within `tolerance_mm`.
pub(super) fn stands_at(centre: Option<Pt>, item_id: &str, places: &[(&str, Pt)], tolerance_mm: f64) -> bool {
    let Some((x, y)) = centre else {
        return false;
    };
    places
        .iter()
        .any(|(id, (px, py))| *id == item_id && (x - px).hypot(y - py) <= tolerance_mm)
}

/// Where an element is, in millimetres: the middle of its footprint (the quantity a blueprint item's place was
/// captured from), else its insertion point. Both are in the project's plan frame by the time they are read.
fn element_centre(item: &crate::contract::Item) -> Option<Pt> {
    if let Some(outer) = item.loops.first() {
        let ring = loop_mm(outer);
        if ring.len() >= 3 {
            return Some(centroid(&ring));
        }
    }
    item.insertion_point.as_ref().map(|p| (p.x * FT_TO_MM, p.y * FT_TO_MM))
}

/// In a room the blueprint was captured from, an item's id IS the element's Revit id: name the pair by it. In any other
/// room the ids mean nothing (element ids are only unique within a model, and a room is only one room).
fn mark_source_ids(
    blueprint: &crate::blueprints::Blueprint,
    room: &RoomRef,
    layout: &[Layout],
    elements: &mut [Element],
) {
    let from_here = blueprint
        .source
        .iter()
        .chain(&blueprint.pushed_from)
        .any(|s| s.model_id == room.model_id && s.room_id == room.room_id);
    if !from_here {
        return;
    }
    for e in elements.iter_mut().filter(|e| layout.iter().any(|l| l.id == e.id)) {
        e.source_item = Some(e.id.clone());
    }
}
