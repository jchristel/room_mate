//! Resolving a blueprint against a room over HTTP: a person's mapping, nudges and additions in the query,
//! the resolver's placements back. A read; it stores nothing.

use super::*;
use crate::blueprints::{self};
use crate::http_error::{projects_dir, to_http};
use crate::service::blueprint_capture::qualify_room;
use crate::service::blueprint_resolve::{resolve_in_room_changes, EdgeMap, Resolution};
use crate::state::Shared;
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct ResolveParams {
    #[serde(default)]
    pub model_id: Option<String>,
    pub room_id: String,
    /// The revision to place; the blueprint's current one when left out.
    #[serde(default)]
    pub revision: Option<u32>,
    /// Pin the edge mapping (blueprint edge `i` to room edge `(i + shift) % edges`); left out,
    /// the best fit by shape is used.
    #[serde(default)]
    pub shift: Option<usize>,
    /// Map the edges by hand: the room edge for each blueprint edge, comma separated
    /// (`2,3,0,1`). Wins over `shift`, and is how a room with a different edge count is placed.
    #[serde(default)]
    pub edge_map: Option<String>,
    /// A room's item overrides to preview, as a JSON array (`[{"item_id":"7","dx_mm":20}]`): what
    /// the assign view sends so the drawing is the server's answer and not a second copy of the
    /// rule. Checked as an assignment's are.
    #[serde(default)]
    pub overrides: Option<String>,
    /// A room's additions to preview, as a JSON array (`[{"id":"add-1","clone_of":"7","edge":2,"along_mm":0,"off_mm":150}]`),
    /// the same way and for the same reason as `overrides`. Checked as an assignment's are.
    #[serde(default)]
    pub additions: Option<String>,
    /// A box laid over the room by hand, as JSON (`{"dx_mm":0,"dy_mm":0,"rotate_deg":0,"sx":1,"sy":1}`,
    /// see `assignments::Frame`). Wins over `edge_map` and `shift`.
    #[serde(default)]
    pub frame: Option<String>,
}

/// The previewed overrides of a resolve, parsed and checked.
pub(super) fn overrides_of(
    params: &ResolveParams,
) -> Result<Vec<crate::assignments::ItemOverride>, (StatusCode, String)> {
    const MAX_CHARS: usize = 200_000;
    let Some(text) = params.overrides.as_deref().filter(|t| !t.trim().is_empty()) else {
        return Ok(Vec::new());
    };
    if text.len() > MAX_CHARS {
        return Err((StatusCode::BAD_REQUEST, format!("overrides is at most {MAX_CHARS} characters")));
    }
    let parsed: Vec<crate::assignments::ItemOverride> = serde_json::from_str(text)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("overrides is not a JSON list of item overrides: {e}")))?;
    crate::assignments::clean_overrides(parsed).map_err(to_http)
}

/// The previewed additions of a resolve, parsed and checked.
pub(super) fn additions_of(
    params: &ResolveParams,
) -> Result<Vec<crate::assignments::ItemAddition>, (StatusCode, String)> {
    const MAX_CHARS: usize = 100_000;
    let Some(text) = params.additions.as_deref().filter(|t| !t.trim().is_empty()) else {
        return Ok(Vec::new());
    };
    if text.len() > MAX_CHARS {
        return Err((StatusCode::BAD_REQUEST, format!("additions is longer than {MAX_CHARS} characters")));
    }
    let parsed: Vec<crate::assignments::ItemAddition> = serde_json::from_str(text)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("additions is not a JSON list of item additions: {e}")))?;
    crate::assignments::clean_additions(parsed).map_err(to_http)
}

pub(super) fn edge_map_of(params: &ResolveParams) -> Result<EdgeMap, (StatusCode, String)> {
    if let Some(text) = params.frame.as_deref().filter(|t| !t.trim().is_empty()) {
        let frame: crate::assignments::Frame =
            serde_json::from_str(text).map_err(|e| (StatusCode::BAD_REQUEST, format!("frame is not a box ({e})")))?;
        let frame = frame.checked().map_err(|m| (StatusCode::BAD_REQUEST, m))?;
        return Ok(EdgeMap::Frame(frame));
    }
    if let Some(text) = params.edge_map.as_deref().filter(|t| !t.trim().is_empty()) {
        let parsed: Result<Vec<usize>, _> = text.split(',').map(|n| n.trim().parse::<usize>()).collect();
        return parsed.map(EdgeMap::Explicit).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                format!("edge_map {text:?} is not a comma separated list of edge numbers"),
            )
        });
    }
    Ok(params.shift.map_or(EdgeMap::Auto, EdgeMap::Shift))
}

#[derive(Serialize)]
pub struct ResolveResponse {
    pub blueprint_id: String,
    pub revision: u32,
    pub room_name: String,
    #[serde(flatten)]
    pub resolution: Resolution,
}

/// Where a blueprint revision's items go in one room. A read: nothing is stored or applied.
pub async fn http_resolve_blueprint(
    State(state): State<Shared>,
    UrlPath((project_id, id)): UrlPath<(String, String)>,
    Query(params): Query<ResolveParams>,
) -> Result<Json<ResolveResponse>, (StatusCode, String)> {
    let blueprint = blueprints::load(&projects_dir(&state)?, &project_id, &id).map_err(to_http)?;
    let number = params.revision.unwrap_or(blueprint.current_revision);
    let Some(revision) = blueprint.revision(number) else {
        return Err((StatusCode::NOT_FOUND, format!("the blueprint has no revision {number}")));
    };
    let room = match qualify_room(&state, &project_id, &params.room_id, params.model_id.as_deref()) {
        Ok(Some(room)) => room,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let mapping = edge_map_of(&params)?;
    let overrides = overrides_of(&params)?;
    let additions = additions_of(&params)?;
    match resolve_in_room_changes(&state, &project_id, &revision.content, &room, &mapping, &overrides, &additions) {
        Ok(Some((room_name, resolution))) => Ok(Json(ResolveResponse {
            blueprint_id: blueprint.id.clone(),
            revision: number,
            room_name,
            resolution,
        })),
        Ok(None) => Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(crate::service::ServiceError::Invalid(msg)) => Err((StatusCode::BAD_REQUEST, msg)),
        Err(crate::service::ServiceError::Internal(e)) => {
            tracing::error!("resolve error: {e:#}");
            Err((StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))
        }
    }
}
