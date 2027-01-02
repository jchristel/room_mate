//! HTTP adapters for blueprints -- the thin half of `crate::blueprints`, as
//! `connections_api` is of `connections`.
//!
//! Reads: the list (with the count of sheets bound to each), one blueprint, and a **capture** of a
//! room, which is a read -- it stores nothing and answers what a blueprint made from that room
//! would hold. The Revit push captures the room here and hands the sheets and tags on as a bundle
//! (`blueprint_bundle`): applied at once for a new blueprint, kept with a pending revision otherwise.
//! Writes (create, add a revision, rename, move the current marker or mark not in use) are
//! HTTP-only, for the reason settings and connections writes are: the MCP server is a
//! separate process and reads the same files.

use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::blueprint_bundle::{self, Bundle};
use crate::blueprints::{
    self, AddRevisionRequest, Blueprint, BlueprintError, BlueprintSummary, CreateRequest, DecideRequest, PushRequest,
    UpdateRequest,
};
use crate::http_error::{projects_dir, to_http};
use crate::service::blueprint_capture::{capture_room, qualify_room};
use crate::service::blueprint_model::{RevisionContent, Skipped};
use crate::sheets::SheetRoom;
use crate::state::Shared;

mod resolve;
mod revit_push;
pub use resolve::*;
pub use revit_push::*;

/// The project's blueprints with the number of sheets bound to each: the store holds no sheets
/// (plan decision 27), so the count is read from the library. Shared by the HTTP list and MCP.
pub fn list_with_sheet_counts(
    projects_dir: &std::path::Path,
    project: &str,
) -> Result<Vec<BlueprintSummary>, BlueprintError> {
    let mut rows = blueprints::list(projects_dir, project)?;
    let sheets = crate::sheets::list(projects_dir, project)
        .map_err(|e| BlueprintError::Internal(anyhow::anyhow!("the sheet library cannot be read: {e:?}")))?;
    for row in &mut rows {
        row.sheets = sheets.iter().filter(|s| s.blueprint.as_deref() == Some(row.id.as_str())).count();
    }
    Ok(rows)
}

pub async fn http_list_blueprints(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
) -> Result<Json<Vec<BlueprintSummary>>, (StatusCode, String)> {
    list_with_sheet_counts(&projects_dir(&state)?, &project_id).map(Json).map_err(to_http)
}

/// `GET /projects/{id}/blueprint-parameters`: the instance parameters the project's blueprints carry, by family: what the
/// settings page lets a person tick (`Settings::blueprint_parameters`). A read; nothing is stored.
pub async fn http_get_blueprint_parameters(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
) -> Result<Json<roommate_shared::settings_api::BlueprintParametersResponse>, (StatusCode, String)> {
    crate::service::blueprint_parameters::list(&projects_dir(&state)?, &project_id)
        .map(Json)
        .map_err(to_http)
}

pub async fn http_get_blueprint(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
) -> Result<Json<Blueprint>, (StatusCode, String)> {
    blueprints::load(&projects_dir(&state)?, &project_id, &id).map(Json).map_err(to_http)
}

pub async fn http_create_blueprint(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(request): Json<CreateRequest>,
) -> Result<(StatusCode, Json<Blueprint>), (StatusCode, String)> {
    let bundle = parse_bundle(request.bundle.clone())?;
    let projects = projects_dir(&state)?;
    if let Some(bundle) = &bundle {
        // Before the blueprint exists: a refusal leaves nothing behind.
        blueprint_bundle::refuse_conflicts(&projects, &project_id, None, bundle)?;
    }
    let created = blueprints::create(&projects, &project_id, request).map_err(to_http)?;
    assign_source_room(&projects, &project_id, &created);
    if let Some(bundle) = bundle {
        // An imported blueprint: its sheets and rules go with it, bound to the new blueprint.
        let room = source_sheet_room(&created);
        blueprint_bundle::apply(&state, &project_id, &created.id, room.as_ref(), &bundle)?;
    }
    Ok((StatusCode::CREATED, Json(created)))
}

/// A blueprint made from a room is assigned to that room when it has no assignment (`assign_source_room_if_free`). Never
/// a reason to refuse the blueprint: a failure is logged and the blueprint stands unassigned.
fn assign_source_room(projects: &std::path::Path, project: &str, blueprint: &Blueprint) -> bool {
    match crate::assignments::assign_source_room_if_free(projects, project, blueprint) {
        Ok(made) => made.is_some(),
        Err(e) => {
            tracing::warn!("blueprint {} could not be assigned to its source room: {e:?}", blueprint.id);
            false
        }
    }
}

fn parse_bundle(value: Option<serde_json::Value>) -> Result<Option<Bundle>, (StatusCode, String)> {
    value
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("the bundle cannot be read: {e}")))
}

/// The room a blueprint was captured from, as a sheet's room link. An imported blueprint may have
/// none, and its sheets are then bound without a room link.
fn source_sheet_room(b: &Blueprint) -> Option<SheetRoom> {
    b.source
        .as_ref()
        .map(|s| SheetRoom { model_id: s.model_id.clone(), room_id: s.room_id.clone() })
}

pub async fn http_add_revision(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(request): Json<AddRevisionRequest>,
) -> Result<Json<Blueprint>, (StatusCode, String)> {
    blueprints::add_revision(&projects_dir(&state)?, &project_id, &id, request)
        .map(Json)
        .map_err(to_http)
}

/// A revision arriving from elsewhere: stored as pending, never current. See `blueprints`.
pub async fn http_push_revision(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(request): Json<PushRequest>,
) -> Result<(StatusCode, Json<Blueprint>), (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    if let Some(bundle) = parse_bundle(request.bundle.clone())? {
        // Refuse now, not when it is accepted: by then the revision would be in and the sheets not.
        blueprint_bundle::refuse_conflicts(&projects, &project_id, Some(&id), &bundle)?;
    }
    blueprints::push(&projects, &project_id, &id, request)
        .map(|b| (StatusCode::ACCEPTED, Json(b)))
        .map_err(to_http)
}

pub async fn http_accept_pending(
    State(state): State<Shared>,
    UrlPath((project_id, id, pending_id)): UrlPath<(String, String, u32)>,
    Json(request): Json<DecideRequest>,
) -> Result<Json<Blueprint>, (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    // The sheets and tags that came with the revision wait with it; read them before it becomes a revision.
    let waiting = blueprints::load(&projects, &project_id, &id)
        .map_err(to_http)?
        .pending
        .iter()
        .find(|p| p.pending_id == pending_id)
        .and_then(|p| p.bundle.clone());
    let accepted = blueprints::accept(&projects, &project_id, &id, pending_id, request).map_err(to_http)?;
    if let Some(bundle) = parse_bundle(waiting)? {
        let room = source_sheet_room(&accepted);
        blueprint_bundle::apply(&state, &project_id, &accepted.id, room.as_ref(), &bundle).map_err(
            |(status, message)| {
                (
                    status,
                    format!("the revision was accepted, but its sheets and tags could not be applied: {message}"),
                )
            },
        )?;
    }
    Ok(Json(accepted))
}

pub async fn http_reject_pending(
    State(state): State<Shared>,
    UrlPath((project_id, id, pending_id)): UrlPath<(String, String, u32)>,
    Json(request): Json<DecideRequest>,
) -> Result<Json<Blueprint>, (StatusCode, String)> {
    blueprints::reject(&projects_dir(&state)?, &project_id, &id, pending_id, request)
        .map(Json)
        .map_err(to_http)
}

pub async fn http_update_blueprint(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(request): Json<UpdateRequest>,
) -> Result<Json<Blueprint>, (StatusCode, String)> {
    blueprints::update(&projects_dir(&state)?, &project_id, &id, request)
        .map(Json)
        .map_err(to_http)
}

#[derive(Deserialize)]
pub struct CaptureParams {
    /// The room's model. Left out, the room id is looked up among the project's rooms and is
    /// refused if more than one model has it.
    #[serde(default)]
    pub model_id: Option<String>,
    pub room_id: String,
}

/// What capturing a room would produce, and nothing stored.
#[derive(Serialize)]
pub struct CaptureResponse {
    pub room_name: String,
    /// The room's model, as the server resolved it, so a caller that named only the room id
    /// can record where the blueprint came from.
    pub model_id: String,
    #[serde(flatten)]
    pub content: RevisionContent,
    /// What capture left out, as numbers.
    pub skipped: Skipped,
}

pub async fn http_capture_blueprint(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Query(params): Query<CaptureParams>,
) -> Result<Json<CaptureResponse>, (StatusCode, String)> {
    let room = match qualify_room(&state, &project_id, &params.room_id, params.model_id.as_deref()) {
        Ok(Some(room)) => room,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    // Reads the project's rooms and FF&E, which can take seconds on a large one; the other
    // service reads run inline in their handlers too.
    let result = capture_room(&state, &project_id, &room);
    match result {
        Ok(Some((captured, room_name))) => Ok(Json(CaptureResponse {
            room_name,
            model_id: room.model_id.clone(),
            content: captured.content,
            skipped: captured.skipped,
        })),
        Ok(None) => Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(crate::service::ServiceError::Invalid(msg)) => Err((StatusCode::BAD_REQUEST, msg)),
        Err(crate::service::ServiceError::Internal(e)) => {
            tracing::error!("capture error: {e:#}");
            Err((StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))
        }
    }
}

pub fn service_error(err: crate::service::ServiceError) -> (StatusCode, String) {
    match err {
        crate::service::ServiceError::Invalid(msg) => (StatusCode::BAD_REQUEST, msg),
        crate::service::ServiceError::Internal(e) => {
            tracing::error!("blueprints error: {e:#}");
            (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
        }
    }
}

/// What the box editor asks: this content, with its reference outline made these nodes, or the
/// rectangle round the room, or the room's own outline.
#[derive(Deserialize)]
pub struct ReshapeBody {
    pub content: RevisionContent,
    #[serde(default)]
    pub nodes: Option<Vec<crate::service::blueprint_model::Point>>,
    /// `rectangle` or `room`, when no nodes are given.
    #[serde(default)]
    pub to: Option<String>,
}

/// Write a blueprint's items and doors again against an edited reference outline, and answer with
/// the content. **Stores nothing**: the page keeps the answer as its draft and a save is the
/// ordinary new revision (`blueprint_reshape`).
pub async fn http_reshape_blueprint(
    UrlPath(_project_id): UrlPath<String>,
    Json(body): Json<ReshapeBody>,
) -> Result<Json<RevisionContent>, (StatusCode, String)> {
    use crate::service::blueprint_reshape::{reshape, Target};
    let target = match (body.nodes, body.to.as_deref()) {
        (Some(nodes), None) => Target::Nodes(nodes.into_iter().map(Into::into).collect()),
        (None, Some("rectangle")) => Target::Rectangle,
        (None, Some("room")) => Target::RoomOutline,
        _ => return Err((StatusCode::BAD_REQUEST, "give either `nodes` or `to` (`rectangle` or `room`)".to_string())),
    };
    reshape(&body.content, target).map(Json).map_err(service_error)
}
