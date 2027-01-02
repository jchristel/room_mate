//! What is done to ONE task after it was made: dismissing and re-queuing it, a person's changes to a queued one, and a
//! session having its sheet task planned again.

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

use crate::blueprints_api::service_error;
use crate::http_error::{projects_dir, to_http};
use crate::service::task_build::{aim_three_ds, replan_rls};
use crate::state::Shared;
use crate::tasks::{self, CameraAims, Task, ViewportMoves};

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

/// What a session sends to have a sheet task planned again.
#[derive(Debug, Deserialize)]
pub struct PlacedItems {
    /// The room's items as the model holds them now, as an FF&E push writes them. Not stored.
    pub items: Vec<crate::contract::Item>,
}

/// A session has populated a room and asks for its sheet task to be planned from what is there
/// (`service::task_build::replan_rls`).
pub async fn http_replan_task(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Json(body): Json<PlacedItems>,
) -> Result<Json<Task>, (StatusCode, String)> {
    let projects = projects_dir(&state)?;
    let task = tasks::load(&projects, &project_id, &id).map_err(to_http)?;
    let planned = replan_rls(&state, &projects, &project_id, &task, body.items).map_err(service_error)?;
    tasks::replace_sheet_plan(&projects, &project_id, &id, planned).map(Json).map_err(to_http)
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
