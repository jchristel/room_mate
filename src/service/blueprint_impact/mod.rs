//! What would change in every room a blueprint is assigned to, if its assignments moved to another revision: a
//! DRY RUN, per room, and nothing is written, queued or stored.
//!
//! Per assignment it resolves the target revision with the room's own mapping, overrides and additions, audits
//! the room against that layout (`blueprint_audit::audit_content`, the same comparison the audit read makes) and
//! reduces the verdicts to what a person would approve (`Action`). Beside it rides the revision diff from the
//! revision the assignment pins to the target (`blueprint_diff`), so a person reads WHY a room is on the list.
//!
//! **An add, a move and a removal are planned.** A removal is only ever an element a task is on record as having
//! placed for an item the layout no longer has (`retired`); nothing else is planned for removal, retype or replacement
//! here: `extra`, `surplus`,
//! `foreign`, `substituted`, `kit_differs`, `mirror_differs` and `parameters_differ` are `report`, which says "look at this" and does nothing. A `move` is
//! a right element a little out of place; an `add` is a layout item nothing in the room is. A family reload is
//! refused (plan 5.4), so a kit that differs is a report whatever the revisions did.
//!
//! **A held override is a decision, not an action.** A nudge made against a recipe the target moved is held by the
//! resolver (`override_stale`) and listed in `held`; the room's status is `needs_decision` until a person says whether
//! it still fits.

use std::collections::BTreeMap;

use serde::Serialize;

use super::blueprint_audit::{audit_basis, audit_content, read_ffe, RoomState, Verdict, VerdictKind};
use super::blueprint_diff::{diff, ItemDiff, OutlineDiff, RevisionDiff};
use super::blueprint_model::RevisionContent;
use super::blueprint_resolve::{Finding, FitKind};
use super::ServiceError;
use crate::assignments::{self, RoomKey};
use crate::blueprints::{self, BlueprintError};
use crate::state::AppState;

/// Which content the assignments would move to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// An accepted revision.
    Revision(u32),
    /// A pushed revision still waiting for review: the question a person asks BEFORE accepting it.
    Pending(u32),
}

/// What a person would approve for one host or item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// A layout item nothing in the room is: place it.
    Add,
    /// The right element, near its place: move it.
    Move,
    /// An element a task placed for an item the layout no longer has: remove it.
    Remove,
    /// Something to look at that nothing is done about.
    Report,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlannedAction {
    pub action: Action,
    /// The audit's verdict this came from, whole: the ids, distances and kit diff a person needs.
    pub verdict: Verdict,
    /// On a `remove`: the item of the target that takes the removed element's place (a type change reads as a retired
    /// element and a new item standing in the same spot). The two are ONE step for a person: a replace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    /// On an `add`: the element it replaces (the other half of `replaced_by`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
}

/// Pair each removal with the add nearest to it within `tolerance_mm`, one to one, so a plan shows "replace X with Y"
/// as one step. Only a display: a replace is still a removal and an add (plan decision 2026-12-10), run in that order.
fn pair_replacements(plan: &mut [PlannedAction], tolerance_mm: f64) {
    let at = |p: &PlannedAction| p.verdict.at_mm;
    let mut taken: Vec<bool> = vec![false; plan.len()];
    let removes: Vec<usize> = (0..plan.len()).filter(|&i| plan[i].action == Action::Remove).collect();
    for r in removes {
        let Some(from) = at(&plan[r]) else { continue };
        let best = (0..plan.len())
            .filter(|&a| plan[a].action == Action::Add && !taken[a])
            .filter_map(|a| at(&plan[a]).map(|to| (a, (to.0 - from.0).hypot(to.1 - from.1))))
            .filter(|(_, d)| *d <= tolerance_mm)
            .min_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((a, _)) = best {
            taken[a] = true;
            plan[r].replaced_by = plan[a].verdict.item_id.clone();
            plan[a].replaces = plan[r].verdict.element_id.clone();
        }
    }
}

/// Where a room stands against the target, worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    /// The assignment could not be read against the target (the pinned revision is gone, or the audit refused).
    Error,
    /// The room is not in the model any more.
    RoomGone,
    /// The assignment's MODEL has no data in this project at all, while others do: it was most likely renamed, so
    /// nothing is judged. The reason names the models that have data; `scripts/rename_models.py` re-keys the store.
    ModelChanged,
    /// The target does not fit the room (`edge_count_differs`, `mirror_image`, `no_fit`): nothing to place.
    CannotJudge,
    /// An override is held against a recipe the target moved: a person decides before anything is planned for it.
    NeedsDecision,
    /// There are actions to approve.
    Changes,
    /// The room already looks like the target, up to reports.
    NoChange,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomImpact {
    pub assignment_id: String,
    pub room: RoomKey,
    pub room_name: String,
    pub pinned_revision: u32,
    pub status: RoomStatus,
    /// Why, for `error`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<FitKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<RoomState>,
    /// Items whose nudge or turn is held (`override_stale`).
    pub held: Vec<String>,
    /// What the resolver said about the target in this room, `override_stale` aside.
    pub findings: Vec<Finding>,
    /// The blueprint's changes between the pinned revision and the target, for the items this room places (and the
    /// ones it no longer does).
    pub item_changes: Vec<ItemDiff>,
    pub plan: Vec<PlannedAction>,
    pub plan_counts: BTreeMap<Action, usize>,
    /// The audit's verdicts by kind, `in_place` and the flags included: what the plan leaves alone.
    pub verdict_counts: BTreeMap<VerdictKind, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetInfo {
    /// The revision number the target is, or would become if accepted.
    pub revision: u32,
    /// Set when the target is a pending revision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlueprintImpact {
    pub blueprint_id: String,
    pub blueprint_name: String,
    pub current_revision: u32,
    pub target: TargetInfo,
    pub outline: OutlineDiff,
    pub rooms: Vec<RoomImpact>,
    /// Rooms by status.
    pub status_counts: BTreeMap<RoomStatus, usize>,
}

fn refuse<T>(reason: impl Into<String>) -> Result<T, ServiceError> {
    Err(ServiceError::Invalid(reason.into()))
}

/// The blueprint and the content of `target`, with the number the target is or would be.
fn load_target(
    projects_dir: &std::path::Path,
    project: &str,
    blueprint_id: &str,
    target: Target,
) -> Result<(blueprints::Blueprint, RevisionContent, TargetInfo), ServiceError> {
    let blueprint = match blueprints::load(projects_dir, project, blueprint_id) {
        Ok(b) => b,
        Err(BlueprintError::NotFound(_)) => return refuse("no such blueprint"),
        Err(e) => return Err(super::task_build::blueprint_error(e)),
    };
    let (content, info) = match target {
        Target::Revision(n) => match blueprint.revision(n) {
            Some(r) => (r.content.clone(), TargetInfo { revision: n, pending_id: None }),
            None => return refuse(format!("the blueprint has no revision {n}")),
        },
        Target::Pending(id) => match blueprint.pending.iter().find(|p| p.pending_id == id) {
            // Accepting makes it the next revision, which is the number a person will see.
            Some(p) => {
                let next = blueprint.revisions.iter().map(|r| r.number).max().unwrap_or(0) + 1;
                (p.content.clone(), TargetInfo { revision: next, pending_id: Some(id) })
            }
            None => return refuse(format!("the blueprint has no pending revision {id}")),
        },
    };
    Ok((blueprint, content, info))
}

/// The revision diff from `from` to `to`. Left out, `from` is the revision before `to`, or the current one when `to`
/// is pending: the question a person asks of a revision, "what does this change".
pub fn blueprint_diff(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    blueprint_id: &str,
    from: Option<u32>,
    to: Target,
) -> Result<RevisionDiff, ServiceError> {
    let (blueprint, content, info) = load_target(projects_dir, project, blueprint_id, to)?;
    let from = match from {
        Some(n) => n,
        None if info.pending_id.is_some() => blueprint.current_revision,
        None => match blueprint.revisions.iter().map(|r| r.number).filter(|n| *n < info.revision).max() {
            Some(n) => n,
            None => {
                return refuse(format!(
                    "revision {} is the first: there is nothing before it to compare with",
                    info.revision
                ))
            }
        },
    };
    let Some(old) = blueprint.revision(from) else {
        return refuse(format!("the blueprint has no revision {from}"));
    };
    let near = state
        .settings()
        .settings_for(project)
        .map(|b| b.blueprint_audit.near_tolerance_mm)
        .unwrap_or_default();
    let near = if near > 0.0 { near } else { 600.0 };
    Ok(diff(&old.content, &content, near))
}

/// Every assignment of a blueprint, read against `target`.
pub fn impact(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    blueprint_id: &str,
    target: Target,
) -> Result<BlueprintImpact, ServiceError> {
    let (blueprint, content, info) = load_target(projects_dir, project, blueprint_id, target)?;
    let (parameter, policy) = audit_basis(state, project)?;
    let mine: Vec<assignments::Assignment> = match assignments::list_raw(projects_dir, project) {
        Ok(all) => all.into_iter().filter(|a| a.blueprint_id == blueprint.id).collect(),
        Err(e) => return Err(super::task_build::blueprint_error(e)),
    };

    // Read once: every room's ledger comes from the same records.
    let tasks = crate::tasks::list_all(projects_dir, project).map_err(|e| ServiceError::Internal(e.into()))?;
    // One diff per pinned revision, not per room.
    let mut diffs: BTreeMap<u32, Option<RevisionDiff>> = BTreeMap::new();
    let mut rooms = Vec::new();
    let ffe = read_ffe(state, project)?;
    for assignment in &mine {
        let from = diffs.entry(assignment.revision).or_insert_with(|| {
            blueprint
                .revision(assignment.revision)
                .map(|r| diff(&r.content, &content, policy.near_tolerance_mm))
        });
        let audited = audit_content(
            state,
            project,
            assignment,
            &blueprint,
            info.revision,
            &content,
            &parameter,
            &policy,
            &tasks,
            ffe.as_ref(),
        );
        let room = match audited {
            Ok(Some((audit, resolution))) => room_impact(assignment, from.as_ref(), audit, resolution),
            Ok(None) => match unknown_model(state, project, &assignment.room.model_id) {
                Some(why) => bare(assignment, RoomStatus::ModelChanged, Some(why)),
                None => bare(assignment, RoomStatus::RoomGone, None),
            },
            Err(ServiceError::Invalid(why)) => bare(assignment, RoomStatus::Error, Some(why)),
            Err(e) => return Err(e),
        };
        rooms.push(room);
    }
    rooms.sort_by(|a, b| (a.status, &a.room_name).cmp(&(b.status, &b.room_name)));

    let mut status_counts: BTreeMap<RoomStatus, usize> = BTreeMap::new();
    for r in &rooms {
        *status_counts.entry(r.status).or_default() += 1;
    }
    // The outline is a fact about the two revisions, so read it from the first diff that exists; with no
    // assignment there is nothing to compare against, and the diff read answers that question.
    let outline = diffs.values().flatten().next().map(|d| d.outline.clone()).unwrap_or(OutlineDiff {
        old_edges: 0,
        new_edges: content.outline.coarse.len(),
        changed: false,
    });
    Ok(BlueprintImpact {
        blueprint_id: blueprint.id.clone(),
        blueprint_name: blueprint.name.clone(),
        current_revision: blueprint.current_revision,
        target: info,
        outline,
        rooms,
        status_counts,
    })
}

/// Why an assignment's model is not one this project holds data for, or `None` when it is (the room is then simply gone)
/// or when the project holds no data at all (nothing was ever pushed, which is a different thing to say).
fn unknown_model(state: &AppState, project: &str, model_id: &str) -> Option<String> {
    let index = state.model_index().ok()?;
    let known: Vec<String> = index
        .into_iter()
        .filter(|r| r.key.project_id == project)
        .map(|r| r.key.model_id)
        .collect();
    if known.is_empty() || known.iter().any(|m| m == model_id) {
        return None;
    }
    Some(format!(
        "the model \"{model_id}\" has no data in this project (renamed?); it holds data for: {}. Nothing is judged; re-key the store with scripts/rename_models.py",
        known.join(", ")
    ))
}

fn bare(a: &assignments::Assignment, status: RoomStatus, reason: Option<String>) -> RoomImpact {
    RoomImpact {
        assignment_id: a.id.clone(),
        room: a.room.clone(),
        room_name: a.room_name.clone(),
        pinned_revision: a.revision,
        status,
        reason,
        fit: None,
        state: None,
        held: Vec::new(),
        findings: Vec::new(),
        item_changes: Vec::new(),
        plan: Vec::new(),
        plan_counts: BTreeMap::new(),
        verdict_counts: BTreeMap::new(),
    }
}

/// The action a verdict asks for, if it asks for one.
fn action_of(kind: VerdictKind) -> Option<Action> {
    match kind {
        VerdictKind::Missing => Some(Action::Add),
        VerdictKind::Moved => Some(Action::Move),
        VerdictKind::Retired => Some(Action::Remove),
        // None of these is acted on: retype and replacement are not built.
        VerdictKind::Extra
        | VerdictKind::Surplus
        | VerdictKind::Foreign
        | VerdictKind::Substituted
        | VerdictKind::KitDiffers
        | VerdictKind::MirrorDiffers
        | VerdictKind::ParametersDiffer
        | VerdictKind::RemovedByHand
        | VerdictKind::MovedOut
        | VerdictKind::NotYetSeen => Some(Action::Report),
        // Right as it is, a room the target does not fit (the status says so) or a flag nothing is done about.
        VerdictKind::InPlace | VerdictKind::PresentByCode | VerdictKind::NoCode | VerdictKind::UnsupportedHost => None,
    }
}

fn room_impact(
    assignment: &assignments::Assignment,
    from: Option<&RevisionDiff>,
    audit: super::blueprint_audit::AssignmentAudit,
    resolution: super::blueprint_resolve::Resolution,
) -> RoomImpact {
    let mut held = Vec::new();
    let mut findings = Vec::new();
    for f in resolution.findings {
        match f {
            Finding::OverrideStale { item } => held.push(item),
            other => findings.push(other),
        }
    }
    let placed: std::collections::HashSet<&str> = resolution.placements.iter().map(|p| p.item_id.as_str()).collect();
    let item_changes: Vec<ItemDiff> = from
        .map(|d| {
            d.changed()
                // An item this room places, or one the target retired (which it no longer places).
                .filter(|c| {
                    placed.contains(c.item_id.as_str())
                        || c.changes.contains(&super::blueprint_diff::ChangeKind::Retired)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    let mut plan: Vec<PlannedAction> = audit
        .audit
        .verdicts
        .iter()
        .filter_map(|v| {
            action_of(v.kind).map(|action| PlannedAction {
                action,
                verdict: v.clone(),
                replaced_by: None,
                replaces: None,
            })
        })
        .collect();
    pair_replacements(&mut plan, audit.audit.place_tolerance_mm);
    let mut plan_counts: BTreeMap<Action, usize> = BTreeMap::new();
    for p in &plan {
        *plan_counts.entry(p.action).or_default() += 1;
    }
    let acts = plan.iter().any(|p| p.action != Action::Report);
    let status = if matches!(audit.fit, FitKind::EdgeCountDiffers | FitKind::MirrorImage | FitKind::NoFit) {
        RoomStatus::CannotJudge
    } else if !held.is_empty() {
        RoomStatus::NeedsDecision
    } else if acts {
        RoomStatus::Changes
    } else {
        RoomStatus::NoChange
    };
    RoomImpact {
        assignment_id: assignment.id.clone(),
        room: assignment.room.clone(),
        room_name: assignment.room_name.clone(),
        pinned_revision: assignment.revision,
        status,
        reason: None,
        fit: Some(audit.fit),
        state: Some(audit.audit.state),
        held,
        findings,
        item_changes,
        plan,
        plan_counts,
        verdict_counts: audit.audit.counts.clone(),
    }
}

#[cfg(test)]
mod tests;
