//! How closely each assigned room matches the blueprint it is assigned: one row per room, for a table and for a
//! colour on the plan. **A read of the audit, worked out every time and stored nowhere.**
//!
//! The score is the share of the blueprint's items that are right: an `in_place` item counts 1, and an item that is
//! there but not as the blueprint has it counts **half** (`moved`, or `kit_differs`, `mirror_differs`,
//! `parameters_differ`: the right thing, flagged), so a room that is all a little off never reads as complying. A
//! missing, removed, moved-out, not-yet-seen or substituted item counts 0. The room's extras (`extra`, `surplus`,
//! `foreign`) do not lower it: they are things the blueprint has no item for, and the table says how many there are.
//! Items the audit does not judge (`no_code`, `unsupported_host`) are not in the share either way.
//!
//! **No score** for a room the blueprint does not fit (`cannot_judge`: there are no places to compare), for a room
//! that has gone or could not be read, and for a blueprint with no judged item. An `empty` room scores 0, and the
//! `state` says it is empty so a reader can tell "nothing there yet" from "everything wrong".
//!
//! The FF&E is read ONCE for every room (`blueprint_audit::read_ffe`): it is the whole project, and a table that
//! audited each room against its own read would assemble it per room.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::blueprint_audit::{audit_basis, audit_content, read_ffe, Audit, RoomState, VerdictKind};
use super::blueprint_resolve::FitKind;
use super::task_build::blueprint_error;
use super::ServiceError;
use crate::assignments::{self, RoomKey};
use crate::blueprints::{self, Blueprint};
use crate::state::AppState;

/// What the read could say about one room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// The room was audited; `state`, `counts` and `score` say how it fares.
    Audited,
    /// The room is not in the model any more.
    RoomGone,
    /// The audit refused (`reason` says why): a blueprint or revision that is gone.
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomCompliance {
    pub assignment_id: String,
    pub blueprint_id: String,
    pub blueprint_name: String,
    /// The revision the room pins, and the one the blueprint is on now.
    pub revision: u32,
    pub current_revision: Option<u32>,
    pub room: RoomKey,
    pub room_name: String,
    pub reading: Reading,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<RoomState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<FitKind>,
    /// `0.0..=1.0`, or none (see the module header).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// How many blueprint items the score is a share of.
    pub items: usize,
    pub counts: BTreeMap<VerdictKind, usize>,
}

/// What an item with this verdict is worth to the share, if it is an item the score counts.
fn worth(kind: VerdictKind) -> Option<f64> {
    match kind {
        VerdictKind::InPlace => Some(1.0),
        VerdictKind::Moved | VerdictKind::KitDiffers | VerdictKind::MirrorDiffers | VerdictKind::ParametersDiffer => {
            Some(0.5)
        }
        VerdictKind::Missing
        | VerdictKind::RemovedByHand
        | VerdictKind::MovedOut
        | VerdictKind::NotYetSeen
        | VerdictKind::Substituted => Some(0.0),
        // Elements with no item, a room the blueprint does not fit, and what the audit does not judge.
        VerdictKind::Extra
        | VerdictKind::Retired
        | VerdictKind::Surplus
        | VerdictKind::Foreign
        | VerdictKind::PresentByCode
        | VerdictKind::NoCode
        | VerdictKind::UnsupportedHost => None,
    }
}

/// `(score, items counted)` for one audit.
pub fn score(audit: &Audit) -> (Option<f64>, usize) {
    if audit.state == RoomState::CannotJudge {
        return (None, 0);
    }
    let worths: Vec<f64> = audit.verdicts.iter().filter_map(|v| worth(v.kind)).collect();
    if worths.is_empty() {
        return (None, 0);
    }
    (Some(worths.iter().sum::<f64>() / worths.len() as f64), worths.len())
}

/// Every assigned room's row, for one blueprint or for the project. Refused, like the audit, when the project names
/// no type-code parameter.
pub fn compliance(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    blueprint_id: Option<&str>,
) -> Result<Vec<RoomCompliance>, ServiceError> {
    let (parameter, policy) = audit_basis(state, project)?;
    let mine: Vec<assignments::Assignment> = match assignments::list_raw(projects_dir, project) {
        Ok(all) => all.into_iter().filter(|a| blueprint_id.is_none_or(|b| a.blueprint_id == b)).collect(),
        Err(e) => return Err(blueprint_error(e)),
    };
    if mine.is_empty() {
        return Ok(Vec::new());
    }
    let tasks = crate::tasks::list_all(projects_dir, project).map_err(|e| ServiceError::Internal(e.into()))?;
    let ffe = read_ffe(state, project)?;
    let mut loaded: HashMap<String, Option<Blueprint>> = HashMap::new();
    let mut rows = Vec::new();
    for a in &mine {
        let blueprint = loaded
            .entry(a.blueprint_id.clone())
            .or_insert_with(|| blueprints::load(projects_dir, project, &a.blueprint_id).ok());
        let mut row = RoomCompliance {
            assignment_id: a.id.clone(),
            blueprint_id: a.blueprint_id.clone(),
            blueprint_name: blueprint.as_ref().map(|b| b.name.clone()).unwrap_or_default(),
            revision: a.revision,
            current_revision: blueprint.as_ref().map(|b| b.current_revision),
            room: a.room.clone(),
            room_name: a.room_name.clone(),
            reading: Reading::Error,
            reason: None,
            state: None,
            fit: None,
            score: None,
            items: 0,
            counts: BTreeMap::new(),
        };
        let Some(blueprint) = blueprint.as_ref() else {
            row.reason = Some("the assignment's blueprint has been deleted".to_string());
            rows.push(row);
            continue;
        };
        let Some(revision) = blueprint.revision(a.revision) else {
            row.reason = Some(format!("the blueprint has no revision {}", a.revision));
            rows.push(row);
            continue;
        };
        match audit_content(
            state,
            project,
            a,
            blueprint,
            revision.number,
            &revision.content,
            &parameter,
            &policy,
            &tasks,
            ffe.as_ref(),
        ) {
            Ok(Some((audited, _))) => {
                (row.score, row.items) = score(&audited.audit);
                row.reading = Reading::Audited;
                row.state = Some(audited.audit.state);
                row.fit = Some(audited.fit);
                row.counts = audited.audit.counts;
            }
            Ok(None) => row.reading = Reading::RoomGone,
            Err(ServiceError::Invalid(why)) => row.reason = Some(why),
            Err(e) => return Err(e),
        }
        rows.push(row);
    }
    // Least compliant first, then by name: what needs a look is at the top. A room with no score follows the scored ones.
    rows.sort_by(|a, b| {
        let key = |r: &RoomCompliance| r.score.unwrap_or(f64::INFINITY);
        key(a).total_cmp(&key(b)).then_with(|| a.room_name.cmp(&b.room_name))
    });
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::blueprint_audit::Verdict;

    fn audit_of(state: RoomState, kinds: &[VerdictKind]) -> Audit {
        let verdict = |kind| Verdict {
            kind,
            item_id: None,
            element_id: None,
            unique_id: None,
            code: None,
            type_name: String::new(),
            family_name: None,
            distance_mm: None,
            turn_deg: None,
            side: None,
            unsupported: None,
            kit: None,
            mirror_differs: false,
            parameters_differ: Vec::new(),
            kit_diff: None,
            paired_by: None,
            seen_mm: None,
            at_mm: None,
            origin_mm: None,
            host_kind: None,
        };
        Audit {
            state,
            place_tolerance_mm: 5.0,
            near_tolerance_mm: 600.0,
            turn_tolerance_deg: 5.0,
            layout_items: 0,
            elements: 0,
            placement_assumed: 0,
            kit_unknown: 0,
            counts: BTreeMap::new(),
            verdicts: kinds.iter().map(|k| verdict(*k)).collect(),
        }
    }

    #[test]
    fn a_moved_item_counts_half_so_a_room_of_small_errors_does_not_read_as_complying() {
        use VerdictKind::*;
        let all_in_place = audit_of(RoomState::Tracked, &[InPlace, InPlace]);
        assert_eq!((Some(1.0), 2), score(&all_in_place));
        let two_moved = audit_of(RoomState::Tracked, &[Moved, Moved]);
        assert_eq!((Some(0.5), 2), score(&two_moved));
        let mixed = audit_of(RoomState::Mixed, &[InPlace, Moved, Missing, RemovedByHand]);
        assert_eq!((Some(0.375), 4), score(&mixed));
    }

    #[test]
    fn extras_and_unjudged_items_are_not_in_the_share() {
        use VerdictKind::*;
        let a = audit_of(RoomState::Untracked, &[InPlace, Extra, Surplus, Foreign, NoCode, UnsupportedHost]);
        assert_eq!((Some(1.0), 1), score(&a));
    }

    #[test]
    fn a_room_the_blueprint_does_not_fit_or_with_nothing_judged_has_no_score_and_an_empty_one_scores_nothing() {
        use VerdictKind::*;
        assert_eq!((None, 0), score(&audit_of(RoomState::CannotJudge, &[PresentByCode, Missing])));
        assert_eq!((None, 0), score(&audit_of(RoomState::Untracked, &[NoCode])));
        assert_eq!((Some(0.0), 2), score(&audit_of(RoomState::Empty, &[Missing, Missing])));
    }
}
