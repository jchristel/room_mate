//! HTTP adapters for room tasks -- the thin half of `crate::tasks`.
//!
//! **Two audiences.** A person makes tasks from assignments (or a library sheet), reads the list
//! and dismisses or resends. A Revit session `POST`s `roomtasks` naming its model to be handed
//! that model's queued tasks (a POST, because asking changes them to in progress) and `POST`s
//! `roomtasks/report` with a status per task. Reads are also MCP tools; every write is HTTP-only.

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::assignments;
use crate::blueprints_api::service_error;
use crate::http_error::{projects_dir, to_http};
use crate::service::blueprint_capture::qualify_room;
use crate::service::rls_plan::{DepthOverride, RlsRequest};
use crate::service::rls_reads::RlsReads;
use crate::service::rls_set::{self, SetPreview, SetRequest};
use crate::service::rls_set_task::{set_task, SetTaskRequest};
use crate::service::rls_tags::TagRequest;
use crate::service::room_locator::RoomRef;
use crate::service::sheet_suggest;
use crate::service::task_build::{
    aim_three_ds, populate_from_assignment, rls_from_sheet, rls_from_sheet_with, update_from_assignment,
    PopulateParams, UpdateParams,
};
use crate::service::ServiceError;
use crate::state::{AppState, Shared};
use crate::tasks::{self, CameraAims, Report, ReportOutcome, Task, TaskState, TaskSummary, UpdateMode, ViewportMoves};

const MAX_ROOMS_PER_REQUEST: usize = 200;

#[derive(Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub state: Option<TaskState>,
}

pub async fn http_list_tasks(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Query(params): Query<ListParams>,
) -> Result<Json<Vec<TaskSummary>>, (StatusCode, String)> {
    tasks::list(&projects_dir(&state)?, &project_id, params.model_id.as_deref(), params.state)
        .map(Json)
        .map_err(to_http)
}

pub async fn http_get_task(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<Task>, (StatusCode, String)> {
    tasks::load(&projects_dir(&state)?, &project_id, &id).map(Json).map_err(to_http)
}

/// A create-RLS request for ONE room, to look at before it is made.
#[derive(Deserialize)]
pub struct RlsPreviewBody {
    pub sheet_id: String,
    pub room_id: String,
    #[serde(default)]
    pub sheet_size: Option<String>,
    #[serde(default)]
    pub depths: Vec<DepthOverride>,
    #[serde(default)]
    pub tags: Option<TagRequest>,
    #[serde(default)]
    pub ignore_base_offset: bool,
}

/// What the task for this room would tell Revit about the sheet size and the elevations, and what
/// it would warn about. A read of a draft: nothing is stored, and the answer is built by the same
/// function the task is made from, so a preview is the task and not a second opinion.
pub async fn http_preview_rls(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<RlsPreviewBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    let room: RoomRef = match qualify_room(&state, &project_id, &body.room_id, None) {
        Ok(Some(room)) => room,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let request = RlsRequest {
        sheet_size: body.sheet_size,
        depths: body.depths,
        overwrite_rls: false,
        tags: Some(body.tags.unwrap_or_default()),
        ignore_base_offset: if body.ignore_base_offset { vec![room.room_id.clone()] } else { Vec::new() },
    };
    match rls_from_sheet(&state, &projects, &project_id, &body.sheet_id, &room, "preview", &request) {
        Ok(new) => Ok(Json(serde_json::json!({ "room": new.room, "rls": new.rls, "findings": new.findings }))),
        Err(e) => Err(service_error(e)),
    }
}

/// The project's sheet layout (`SheetLayoutPolicy`), for the pages that draw sheets; empty when it sets none.
pub async fn http_sheet_layout(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
) -> Json<crate::settings::SheetLayoutPolicy> {
    Json(
        state
            .settings()
            .settings_for(&project_id)
            .map(|s| s.sheet_layout.clone())
            .unwrap_or_default(),
    )
}

/// What a room layout sheet SET of these adjacent rooms would be (`service::rls_set`): whether they make a set, the
/// lead room, the library sheets ranked against the set as one room, and the views with their paper sizes on the chosen
/// (or best) sheet. A read: nothing is stored. The library is read as `/sheets/solve` reads it, leaving out the sheets
/// bound to a blueprint that is not in use.
pub async fn http_preview_rls_set(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<SetRequest>,
) -> Result<Json<SetPreview>, (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    let (records, ctx) = set_inputs(&state, &projects, &project_id)?;
    rls_set::preview(&state, &project_id, &ctx, &records, &body)
        .map(Json)
        .map_err(service_error)
}

/// What a set preview reads, and so what a set task reads: the library without the sheets of blueprints not in use,
/// and the project's rooms and item counts. One function, so a task is made from exactly what was previewed.
fn set_inputs(
    state: &AppState,
    projects: &std::path::Path,
    project_id: &str,
) -> Result<(Vec<crate::sheets::SheetRecord>, sheet_suggest::Context), (StatusCode, String)> {
    let records = crate::sheets::load_in_use(projects, project_id).map_err(to_http)?;
    match sheet_suggest::context(state, project_id) {
        Ok(Some(ctx)) => Ok((records, ctx)),
        Ok(None) => Err((StatusCode::NOT_FOUND, "this project has no rooms".to_string())),
        Err(e) => Err(service_error(e)),
    }
}

/// What to make. `populate_room` and `update_room` name assignments (one task per assignment);
/// `create_rls` names a library sheet and the rooms to make sheets for; `create_rls_set` is one task for a set
/// of rooms and its layout.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CreateBody {
    PopulateRoom {
        assignment_ids: Vec<String>,
        /// Ignored: the task works in the phase its room's model is in on the server (`model_phase`), so a typed
        /// phase cannot disagree with the project. Still accepted so a client written before that does not fail.
        #[serde(default)]
        #[allow(dead_code)]
        phase: Option<String>,
        #[serde(default)]
        overwrite_layout: bool,
        #[serde(default)]
        create_rls: bool,
        #[serde(default)]
        overwrite_rls: bool,
    },
    CreateRls {
        sheet_id: String,
        room_ids: Vec<String>,
        /// Ignored: the views take the phase of their room, read in Revit. Still accepted so a client
        /// written before that does not fail.
        #[serde(default)]
        #[allow(dead_code)]
        phase: Option<String>,
        #[serde(default)]
        overwrite_rls: bool,
        /// Carry the project's tag rules for the sheet's viewport types. On by default, which is
        /// what a request written before the field meant; the library page turns it off, because a
        /// sheet made on its own is the layout and nothing placed on it.
        #[serde(default = "yes")]
        with_tags: bool,
        /// `a0` to `a3`: the size of the sheets made. Absent: the template's own.
        #[serde(default)]
        sheet_size: Option<String>,
        /// Changes to how far an elevation looks, by the template's view id.
        #[serde(default)]
        depths: Vec<DepthOverride>,
        /// What a person decided about untagged items (`rls_tags`). Ignored without `with_tags`.
        #[serde(default)]
        tags: Option<TagRequest>,
        /// The rooms whose base offset their elevations ignore, starting at the level (`rls_plan::RlsRequest`).
        #[serde(default)]
        ignore_base_offset: Vec<String>,
    },
    /// The sheets of ONE set of adjacent rooms, as a person laid them out in the composer (`rls_set_task`).
    CreateRlsSet(SetTaskRequest),
    /// Bring rooms populated earlier back in line with their assignments' blueprints.
    UpdateRoom {
        assignment_ids: Vec<String>,
        /// Ignored, as for `populate_room`: the room's model decides.
        #[serde(default)]
        #[allow(dead_code)]
        phase: Option<String>,
        mode: UpdateMode,
        /// Defaults to true: report the difference and write nothing.
        #[serde(default = "yes")]
        dry_run: bool,
        /// Only these layout items, and an item a person took out by hand among them is added again. Empty: every item the
        /// update finds, and what a person removed is left alone. Used by the compare page's one-item *add it back*.
        #[serde(default)]
        only_items: Vec<String>,
    },
}

fn yes() -> bool {
    true
}

/// What happened to one room of a request: the task made, or why not.
#[derive(Serialize)]
pub struct Made {
    /// The assignment id or room id the request named.
    pub subject: String,
    pub room_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// The phase a populate or update task works in: the one the room's model is in on the server. **Never typed**, because
/// a phase that disagrees with the project would make the plug-in read and write the wrong phase's content (an
/// overwrite deletes it), and the server already knows the one the model's pushes agreed on. A model with no phase is
/// a row saying so, never a guess.
fn model_phase_of(state: &AppState, project_id: &str, model_id: &str) -> Result<String, String> {
    let key = crate::state::ModelKey { project_id: project_id.to_string(), model_id: model_id.to_string() };
    match state.model_phase(&key) {
        Ok(Some(phase)) if !phase.trim().is_empty() => Ok(phase),
        Ok(_) => Err(format!(
            "the model {model_id} has no phase on the server: push its rooms from Revit first"
        )),
        Err(e) => Err(format!("the model's phase could not be read: {e}")),
    }
}

/// The assignment an id names and the phase its room's model is in, or the row saying why there is neither.
fn assignment_and_phase<'a>(
    state: &AppState,
    project_id: &str,
    all: &'a [assignments::Assignment],
    id: &str,
) -> Result<(&'a assignments::Assignment, String), Box<Made>> {
    let Some(assignment) = all.iter().find(|a| a.id == id) else {
        return Err(Box::new(refusal(id, "", "no such assignment".to_string())));
    };
    let phase = model_phase_of(state, project_id, &assignment.room.model_id)
        .map_err(|reason| Box::new(refusal(id, &assignment.room_name, reason)))?;
    Ok((assignment, phase))
}

fn refusal(subject: &str, room_name: &str, reason: String) -> Made {
    Made {
        subject: subject.to_string(),
        room_name: room_name.to_string(),
        task: None,
        refused: Some(reason),
    }
}

fn queue(projects: &std::path::Path, project: &str, subject: &str, new: crate::tasks::NewTask) -> Made {
    let room_name = new.room.name.clone();
    match tasks::create(projects, project, new) {
        Ok(task) => Made {
            subject: subject.to_string(),
            room_name,
            task: Some(TaskSummary::from(&task)),
            refused: None,
        },
        Err(e) => refusal(subject, &room_name, e.to_string()),
    }
}

/// Make tasks. **Each room stands alone**: one that cannot be made into a task is a row saying
/// why, and the rest are still queued.
// One arm per kind of task, each a loop over its rooms; splitting them would only scatter the one request's rules.
#[allow(clippy::too_many_lines)]
pub async fn http_create_tasks(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<CreateBody>,
) -> Result<(StatusCode, Json<Vec<Made>>), (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    let mut out = Vec::new();
    match body {
        CreateBody::PopulateRoom { assignment_ids, overwrite_layout, create_rls, overwrite_rls, .. } => {
            if assignment_ids.len() > MAX_ROOMS_PER_REQUEST {
                return Err((StatusCode::BAD_REQUEST, format!("at most {MAX_ROOMS_PER_REQUEST} rooms at a time")));
            }
            let all = assignments::list_raw(&projects, &project_id).map_err(to_http)?;
            for id in assignment_ids {
                let (assignment, phase) = match assignment_and_phase(&state, &project_id, &all, &id) {
                    Ok(found) => found,
                    Err(row) => {
                        out.push(*row);
                        continue;
                    }
                };
                let params = PopulateParams { phase, overwrite_layout, create_rls, overwrite_rls };
                match populate_from_assignment(&state, &projects, &project_id, assignment, &params) {
                    Ok(new) => out.push(queue(&projects, &project_id, &id, new)),
                    Err(ServiceError::Invalid(reason)) => out.push(refusal(&id, &assignment.room_name, reason)),
                    Err(e) => return Err(service_error(e)),
                }
            }
        }
        CreateBody::UpdateRoom { assignment_ids, mode, dry_run, only_items, .. } => {
            if assignment_ids.len() > MAX_ROOMS_PER_REQUEST {
                return Err((StatusCode::BAD_REQUEST, format!("at most {MAX_ROOMS_PER_REQUEST} rooms at a time")));
            }
            let all = assignments::list_raw(&projects, &project_id).map_err(to_http)?;
            for id in assignment_ids {
                let (assignment, phase) = match assignment_and_phase(&state, &project_id, &all, &id) {
                    Ok(found) => found,
                    Err(row) => {
                        out.push(*row);
                        continue;
                    }
                };
                let params = UpdateParams { phase, mode, dry_run, only_items: only_items.clone() };
                match update_from_assignment(&state, &projects, &project_id, assignment, &params) {
                    Ok(new) => out.push(queue(&projects, &project_id, &id, new)),
                    Err(ServiceError::Invalid(reason)) => out.push(refusal(&id, &assignment.room_name, reason)),
                    Err(e) => return Err(service_error(e)),
                }
            }
        }
        CreateBody::CreateRlsSet(request) => {
            // one task for the whole set: its row names the lead room, or says why there is none
            let (records, ctx) = set_inputs(&state, &projects, &project_id)?;
            let subject = request.room_ids.join(",");
            match set_task(&state, &project_id, &ctx, &records, &request) {
                Ok(new) => out.push(queue(&projects, &project_id, &subject, new)),
                Err(ServiceError::Invalid(reason)) => out.push(refusal(&subject, "", reason)),
                Err(e) => return Err(service_error(e)),
            }
        }
        CreateBody::CreateRls {
            sheet_id,
            room_ids,
            phase: _,
            overwrite_rls,
            with_tags,
            sheet_size,
            depths,
            tags,
            ignore_base_offset,
        } => {
            let request = RlsRequest {
                ignore_base_offset,
                sheet_size,
                depths,
                overwrite_rls,
                tags: with_tags.then(|| tags.unwrap_or_default()),
            };
            if room_ids.len() > MAX_ROOMS_PER_REQUEST {
                return Err((StatusCode::BAD_REQUEST, format!("at most {MAX_ROOMS_PER_REQUEST} rooms at a time")));
            }
            // the project's rooms and FF&E are read once for every room of the request (`rls_reads`)
            let reads = RlsReads::new(&state, &project_id);
            for room_id in room_ids {
                let room: RoomRef = match reads.qualify(&room_id) {
                    Ok(Some(room)) => room,
                    Ok(None) => {
                        out.push(refusal(&room_id, "", "no such room in this project".to_string()));
                        continue;
                    }
                    Err(ServiceError::Invalid(reason)) => {
                        out.push(refusal(&room_id, "", reason));
                        continue;
                    }
                    Err(e) => return Err(service_error(e)),
                };
                match rls_from_sheet_with(&reads, &projects, &sheet_id, &room, crate::tasks::ROOM_OWN_PHASE, &request) {
                    Ok(mut new) => {
                        if !with_tags {
                            new.tag_rules.clear();
                        }
                        out.push(queue(&projects, &project_id, &room_id, new));
                    }
                    Err(ServiceError::Invalid(reason)) => out.push(refusal(&room_id, "", reason)),
                    Err(e) => return Err(service_error(e)),
                }
            }
        }
    }
    Ok((StatusCode::CREATED, Json(out)))
}

#[derive(Deserialize)]
pub struct ClaimBody {
    /// The model the session has open: tasks are asked for by it.
    pub model_id: String,
    /// Only tasks of these kinds; absent or empty, every kind.
    #[serde(default)]
    pub kinds: Vec<crate::tasks::TaskKind>,
    /// Only these tasks (the ones a person ticked); absent or empty, all of them.
    #[serde(default)]
    pub task_ids: Vec<String>,
}

/// A Revit session asks for its model's tasks. Every queued one is handed over, in full, and
/// marked in progress, so another session is not given it.
pub async fn http_claim_tasks(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<ClaimBody>,
) -> Result<Json<Vec<Task>>, (StatusCode, String)> {
    tasks::claim_chosen(&projects_dir(&state)?, &project_id, &body.model_id, &body.kinds, &body.task_ids)
        .map(Json)
        .map_err(to_http)
}

#[derive(Deserialize)]
pub struct ReportBody {
    pub reports: Vec<Report>,
}

/// A Revit session reports the tasks it was handed: a status each, with what it found.
pub async fn http_report_tasks(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<ReportBody>,
) -> Result<Json<Vec<ReportOutcome>>, (StatusCode, String)> {
    tasks::report(&projects_dir(&state)?, &project_id, body.reports)
        .map(Json)
        .map_err(to_http)
}

pub async fn http_dismiss_task(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<Task>, (StatusCode, String)> {
    tasks::dismiss(&projects_dir(&state)?, &project_id, &id).map(Json).map_err(to_http)
}

pub async fn http_resend_task(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<Task>, (StatusCode, String)> {
    tasks::resend(&projects_dir(&state)?, &project_id, &id).map(Json).map_err(to_http)
}

/// A person moves viewports on a queued task's sheet (`tasks::move_viewports`).
pub async fn http_move_task_viewports(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(body): Json<ViewportMoves>,
) -> Result<Json<Task>, (StatusCode, String)> {
    tasks::move_viewports(&projects_dir(&state)?, &project_id, &id, body)
        .map(Json)
        .map_err(to_http)
}

/// A person aims a queued task's 3D views in plan (`tasks::replace_three_ds`): the walls to hide are worked out again.
pub async fn http_aim_task_cameras(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(body): Json<CameraAims>,
) -> Result<Json<Task>, (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    let task = tasks::load(&projects, &project_id, &id).map_err(to_http)?;
    tasks::check_aimable(&task).map_err(to_http)?;
    let aims: Vec<(usize, [f64; 2])> = body.cameras.iter().map(|c| (c.index, c.direction)).collect();
    let plans = aim_three_ds(&state, &project_id, &task, &aims).map_err(service_error)?;
    tasks::replace_three_ds(&projects, &project_id, &id, plans).map(Json).map_err(to_http)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A create-RLS request names no phase: the views take their room's. One that still sends a
    /// phase (an older client) is accepted and the phase is ignored.
    #[test]
    fn test_a_create_rls_request_needs_no_phase_and_ignores_one() {
        let bare: CreateBody =
            serde_json::from_str(r#"{"kind":"create_rls","sheet_id":"s","room_ids":["1"]}"#).unwrap();
        assert!(matches!(bare, CreateBody::CreateRls { phase: None, .. }));
        let old: CreateBody =
            serde_json::from_str(r#"{"kind":"create_rls","sheet_id":"s","room_ids":["1"],"phase":"New"}"#).unwrap();
        assert!(matches!(old, CreateBody::CreateRls { phase: Some(_), .. }));
    }

    /// A populate or update request needs no phase either; an older client that sends one is still accepted.
    #[test]
    fn test_a_populate_or_update_request_needs_no_phase() {
        let bare: CreateBody =
            serde_json::from_str(r#"{"kind":"update_room","assignment_ids":["a"],"mode":"items"}"#).unwrap();
        assert!(matches!(bare, CreateBody::UpdateRoom { phase: None, .. }));
        let old: CreateBody =
            serde_json::from_str(r#"{"kind":"populate_room","assignment_ids":["a"],"phase":"New Construction"}"#)
                .unwrap();
        assert!(matches!(old, CreateBody::PopulateRoom { phase: Some(_), .. }));
    }
}
