//! HTTP adapters for assignments -- the thin half of `crate::assignments`.
//!
//! The list is a read; assigning and removing are HTTP-only writes, for the reason every
//! authored write is (the MCP server is a separate process reading the same files).
//! The room arrives as an id with the model optional, because the plan's room rows name
//! no model: it is qualified the way capture and resolve qualify it, and refused naming the
//! models when the id is ambiguous.

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::assignments::{
    self, AssignRequest, Assignment, AssignmentRow, ItemAddition, ItemOverride, Mapping, RoomKey,
};
use crate::blueprints;
use crate::blueprints_api::service_error;
use crate::http_error::{projects_dir, to_http};
use crate::service::blueprint_audit::{audit_assignment, audit_view, AssignmentAudit, AuditView};
use crate::service::blueprint_capture::{qualify_room, room_ring};
use crate::service::blueprint_compliance::{compliance, RoomCompliance};
use crate::service::blueprint_deviation::{self, DeviationRequest};
use crate::service::blueprint_diff::RevisionDiff;
use crate::service::blueprint_impact::{self, BlueprintImpact, Target};
use crate::service::blueprint_solve::{solve_rooms, RoomSolve};
use crate::state::Shared;

pub async fn http_list_assignments(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
) -> Result<Json<Vec<AssignmentRow>>, (StatusCode, String)> {
    assignments::list(&projects_dir(&state)?, &project_id).map(Json).map_err(to_http)
}

#[derive(Deserialize)]
pub struct AssignBody {
    pub blueprint_id: String,
    #[serde(default)]
    pub revision: Option<u32>,
    pub room_id: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub mapping: Mapping,
    /// This room's changes to single items. Left out, the room's existing ones are KEPT (a client
    /// written before they existed must not clear them by assigning again); `[]` clears them.
    #[serde(default)]
    pub overrides: Option<Vec<ItemOverride>>,
    /// Items this room has that the blueprint does not. Same rule as `overrides`: left out keeps them, `[]` clears.
    #[serde(default)]
    pub additions: Option<Vec<ItemAddition>>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Put a blueprint in a room, replacing the room's existing assignment.
pub async fn http_assign(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<AssignBody>,
) -> Result<Json<Assignment>, (StatusCode, String)> {
    let room = match qualify_room(&state, &project_id, &body.room_id, body.model_id.as_deref()) {
        Ok(Some(room)) => room,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let room_name = match room_ring(&state, &project_id, &room) {
        Ok(Some((name, _))) => name,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let request = AssignRequest {
        blueprint_id: body.blueprint_id,
        revision: body.revision,
        room: RoomKey { model_id: room.model_id, room_id: room.room_id },
        room_name,
        mapping: body.mapping,
        overrides: body.overrides,
        additions: body.additions,
        note: body.note,
    };
    assignments::assign(&projects_dir(&state)?, &project_id, request)
        .map(Json)
        .map_err(to_http)
}

pub async fn http_delete_assignment(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    assignments::delete(&projects_dir(&state)?, &project_id, &id).map_err(to_http)?;
    Ok(StatusCode::NO_CONTENT)
}

/// An assigned room as a drawing needs it: the audit, the room's outline, where the blueprint puts each item and every
/// element with its footprint and properties (`service::blueprint_audit::audit_view`). A read: nothing is stored.
pub async fn http_audit_view(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<AuditView>, (StatusCode, String)> {
    match audit_view(&state, &projects_dir(&state)?, &project_id, &id).map_err(service_error)? {
        Some(view) => Ok(Json(view)),
        None => Err((
            StatusCode::NOT_FOUND,
            "no such assignment, or its room is not in the model any more".to_string(),
        )),
    }
}

/// Settle one deviation of an assigned room for that room only: keep a moved item where it stands, or leave out an item
/// the room no longer holds (`service::blueprint_deviation`). Writes the room's item overrides; nothing goes to Revit.
pub async fn http_deviation(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(body): Json<DeviationRequest>,
) -> Result<Json<Assignment>, (StatusCode, String)> {
    match blueprint_deviation::settle(&state, &projects_dir(&state)?, &project_id, &id, &body).map_err(service_error)? {
        Some(saved) => Ok(Json(saved)),
        None => Err((
            StatusCode::NOT_FOUND,
            "no such assignment, or its room is not in the model any more".to_string(),
        )),
    }
}

#[derive(Debug, Deserialize)]
pub struct ComplianceParams {
    /// Only this blueprint's rooms; every assigned room of the project when omitted.
    #[serde(default)]
    pub blueprint: Option<String>,
}

/// How closely each assigned room matches its blueprint, one row per room (`service::blueprint_compliance`): the
/// audit's answer reduced to a score, for the blueprints page's table and the plan's colour. A read: worked out every
/// time and stored nowhere.
pub async fn http_blueprint_compliance(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Query(params): Query<ComplianceParams>,
) -> Result<Json<Vec<RoomCompliance>>, (StatusCode, String)> {
    compliance(&state, &projects_dir(&state)?, &project_id, params.blueprint.as_deref())
        .map(Json)
        .map_err(service_error)
}

/// What is in an assigned room against what its blueprint says should be: each element and item judged by code and
/// place (`service::blueprint_audit`). A read: nothing is moved, added or removed, and nothing is stored.
pub async fn http_audit_assignment(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<AssignmentAudit>, (StatusCode, String)> {
    match audit_assignment(&state, &projects_dir(&state)?, &project_id, &id).map_err(service_error)? {
        Some(audit) => Ok(Json(audit)),
        None => Err((
            StatusCode::NOT_FOUND,
            "no such assignment, or its room is not in the model any more".to_string(),
        )),
    }
}

/// Which revision a diff or an impact read is about: an accepted one (`revision`, the current when both are left out) or
/// a pushed one still waiting for review (`pending`). `from` is the diff's other side.
#[derive(Debug, Deserialize)]
pub struct ChangeParams {
    #[serde(default)]
    pub from: Option<u32>,
    #[serde(default)]
    pub revision: Option<u32>,
    #[serde(default)]
    pub pending: Option<u32>,
    /// Plan putting back the items a person took out by hand (`removed_by_hand`) as adds. Off unless asked for.
    #[serde(default)]
    pub readd_removed: bool,
}

impl ChangeParams {
    /// The target, `None` when neither is named (the current revision, which the caller looks up).
    pub fn target(
        &self,
        current: impl FnOnce() -> Result<u32, (StatusCode, String)>,
    ) -> Result<Target, (StatusCode, String)> {
        match (self.revision, self.pending) {
            (Some(_), Some(_)) => {
                Err((StatusCode::BAD_REQUEST, "name a revision or a pending one, not both".to_string()))
            }
            (Some(n), None) => Ok(Target::Revision(n)),
            (None, Some(p)) => Ok(Target::Pending(p)),
            (None, None) => current().map(Target::Revision),
        }
    }
}

fn current_revision(
    state: &Shared,
    project_id: &str,
    blueprint: &str,
) -> impl FnOnce() -> Result<u32, (StatusCode, String)> {
    let dir = projects_dir(state);
    let (project_id, blueprint) = (project_id.to_string(), blueprint.to_string());
    move || {
        blueprints::load(&dir?, &project_id, &blueprint)
            .map(|b| b.current_revision)
            .map_err(to_http)
    }
}

/// What changed between two revisions of a blueprint, item by item (`service::blueprint_diff`). A read: derived each
/// time, stored nowhere.
pub async fn http_blueprint_diff(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Query(params): Query<ChangeParams>,
) -> Result<Json<RevisionDiff>, (StatusCode, String)> {
    let target = params.target(current_revision(&state, &project_id, &id))?;
    blueprint_impact::blueprint_diff(&state, &projects_dir(&state)?, &project_id, &id, params.from, target)
        .map(Json)
        .map_err(service_error)
}

/// What would change in every room a blueprint is assigned to if its assignments moved to another revision: a dry
/// run per room (`service::blueprint_impact`). A read: nothing is written, queued or stored.
pub async fn http_blueprint_impact(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Query(params): Query<ChangeParams>,
) -> Result<Json<BlueprintImpact>, (StatusCode, String)> {
    let target = params.target(current_revision(&state, &project_id, &id))?;
    blueprint_impact::impact(&state, &projects_dir(&state)?, &project_id, &id, target, params.readd_removed)
        .map(Json)
        .map_err(service_error)
}

#[derive(Deserialize)]
pub struct SolveBody {
    #[serde(default)]
    pub revision: Option<u32>,
    pub room_ids: Vec<String>,
}

const MAX_ROOMS_PER_BATCH: usize = 500;

/// How one blueprint revision does in each of several rooms, best fit by shape and doors. A read:
/// nothing is stored. A POST only because the list of rooms can be long.
pub async fn http_solve_blueprint(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(body): Json<SolveBody>,
) -> Result<Json<Vec<RoomSolve>>, (StatusCode, String)> {
    if body.room_ids.len() > MAX_ROOMS_PER_BATCH {
        return Err((StatusCode::BAD_REQUEST, format!("at most {MAX_ROOMS_PER_BATCH} rooms at a time")));
    }
    let blueprint = blueprints::load(&projects_dir(&state)?, &project_id, &id).map_err(to_http)?;
    let number = body.revision.unwrap_or(blueprint.current_revision);
    let Some(revision) = blueprint.revision(number) else {
        return Err((StatusCode::NOT_FOUND, format!("the blueprint has no revision {number}")));
    };
    solve_rooms(&state, &project_id, &revision.content, &body.room_ids)
        .map(Json)
        .map_err(service_error)
}

#[derive(Deserialize)]
pub struct AssignManyBody {
    pub blueprint_id: String,
    #[serde(default)]
    pub revision: Option<u32>,
    pub room_ids: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// What happened to one room of a batch.
#[derive(Serialize)]
pub struct AssignOutcome {
    pub room_id: String,
    pub assigned: bool,
    /// Why not, when not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Put one blueprint revision in each of several rooms at the best fit, replacing each room's
/// assignment. **Best fit only**: a mapping by hand is a decision about one room and is made in
/// the single-room view. Each room stands alone, so one that cannot be assigned is a row saying
/// so and the rest still are.
pub async fn http_assign_many(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<AssignManyBody>,
) -> Result<Json<Vec<AssignOutcome>>, (StatusCode, String)> {
    if body.room_ids.len() > MAX_ROOMS_PER_BATCH {
        return Err((StatusCode::BAD_REQUEST, format!("at most {MAX_ROOMS_PER_BATCH} rooms at a time")));
    }
    let projects = projects_dir(&state)?;
    let mut out = Vec::new();
    for room_id in body.room_ids {
        let one = async {
            let room = match qualify_room(&state, &project_id, &room_id, None) {
                Ok(Some(room)) => room,
                Ok(None) => return Err("no such room in this project".to_string()),
                Err(e) => return Err(service_error(e).1),
            };
            let room_name = match room_ring(&state, &project_id, &room) {
                Ok(Some((name, _))) => name,
                Ok(None) => return Err("no such room in this project".to_string()),
                Err(e) => return Err(service_error(e).1),
            };
            let request = AssignRequest {
                blueprint_id: body.blueprint_id.clone(),
                revision: body.revision,
                room: RoomKey { model_id: room.model_id, room_id: room.room_id },
                room_name,
                mapping: Mapping::default(),
                overrides: None,
                additions: None,
                note: body.note.clone(),
            };
            assignments::assign(&projects, &project_id, request).map(|_| ()).map_err(|e| to_http(e).1)
        };
        let result = one.await;
        out.push(AssignOutcome { room_id, assigned: result.is_ok(), error: result.err() });
    }
    Ok(Json(out))
}
