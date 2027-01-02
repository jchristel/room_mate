//! The Revit add-in's blueprint push: a room and its sheets in, captured here, then made a new blueprint or
//! kept as a pending revision of the one that already has its name.

use super::*;
use crate::blueprint_bundle::{self, Applied, Bundle};
use crate::blueprints::{self, CreateRequest, PushRequest, SourceRoom};
use crate::http_error::{projects_dir, to_http};
use crate::service::blueprint_capture::{capture_room_like, qualify_room};
use crate::service::blueprint_model::{BlueprintSheet, RevisionContent, Skipped};
use crate::sheets::SheetRoom;
use crate::state::Shared;
use crate::storage::SnapshotKind;
use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

/// What the Revit push sends: a room, the sheets chosen for it, and the name of the blueprint.
/// **The room data is not sent**: the server captures it from the rooms and FF&E already pushed
/// (one capture rule, in Rust), so the plugin only says which room and which sheets.
#[derive(Deserialize)]
pub struct RevitPushBody {
    pub name: String,
    pub room_id: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// Who pushed, for the timeline (for example the Revit document's title).
    #[serde(default)]
    pub origin: Option<String>,
    pub sheets: Vec<BlueprintSheet>,
    /// The tags read from the sheets (`tag_rules::Observation`), or absent when the push did not read
    /// them; with the parameter their type codes were read from.
    #[serde(default)]
    pub observations: Option<serde_json::Value>,
    #[serde(default)]
    pub type_code_parameter: String,
}

#[derive(Serialize)]
pub struct RevitPushOutcome {
    pub blueprint_id: String,
    pub name: String,
    /// `created` (a new blueprint, revision 1 current) or `pending` (a revision of the blueprint
    /// of that name, waiting for a person to accept it).
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_id: Option<u32>,
    pub room_name: String,
    pub skipped: Skipped,
    /// How many of the push's sheets the sheet library took, bound to the blueprint (created,
    /// updated or held for a decision). 0 for a pending revision: its sheets and tags wait for it.
    pub library_sheets: usize,
    /// Sheets that were bound to the blueprint and are not in this push: generic now.
    pub unlinked_sheets: usize,
    /// What the tags became, for a new blueprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<crate::tag_rules::ObservationOutcome>,
    /// Tag rules that were bound and are no longer written: merged into generic.
    pub unlinked_tag_rules: usize,
    /// The sheets and tags are held with the pending revision until it is accepted.
    pub waiting: bool,
    /// The new blueprint was assigned to the room it came from (a room with an assignment keeps it; a pending revision assigns nothing).
    pub assigned_to_source_room: bool,
    /// How many items the revision holds.
    pub items: usize,
    /// When the FF&E push the items were read from was taken (its `taken_at`): a blueprint is built from the last
    /// FF&E push, never from Revit as it is now, so a person who has changed the room since sees here that the push
    /// is out of date. Absent when the store cannot say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ffe_taken_at: Option<String>,
}

/// The newest accepted revision's content, which a re-push is captured like.
pub(super) fn latest_content(
    projects: &std::path::Path,
    project: &str,
    id: &str,
) -> Result<Option<RevisionContent>, (StatusCode, String)> {
    let found = blueprints::load(projects, project, id).map_err(to_http)?;
    Ok(found.revisions.last().map(|r| r.content.clone()))
}

/// When the FF&E push a model's items are read from was taken (`None` when the store cannot say).
pub(super) fn ffe_taken_at(state: &Shared, project: &str, model_id: &str) -> Option<String> {
    let index = state.model_index().ok()?;
    let row = index.into_iter().find(|r| r.key.project_id == project && r.key.model_id == model_id)?;
    row.latest.get(&SnapshotKind::Ffe).cloned()
}

/// A blueprint from Revit: the room as the server holds it, plus the sheets the user chose.
/// **The only way a blueprint is made** (plan decision 18), so sheets are required; they go to the
/// sheet library bound to the blueprint, with its tags (`blueprint_bundle`, decision 27). A name the
/// project already has becomes a pending revision of that blueprint, never an overwrite (decision
/// 10), and its sheets and tags wait with it until it is accepted; a new name creates the blueprint
/// and applies them at once.
pub async fn http_push_from_revit(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
    Json(body): Json<RevitPushBody>,
) -> Result<(StatusCode, Json<RevitPushOutcome>), (StatusCode, String)> {
    if body.sheets.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "a blueprint push carries the room's layout sheets; pick at least one".to_string(),
        ));
    }
    let room = match qualify_room(&state, &project_id, &body.room_id, body.model_id.as_deref()) {
        Ok(Some(room)) => room,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let projects = projects_dir(&state)?;
    let name = body.name.trim().to_string();
    let existing = blueprints::list(&projects, &project_id)
        .map_err(to_http)?
        .into_iter()
        .find(|b| b.name == name);
    // A re-push keeps the reference outline the blueprint has (a person's reshape) while the room is still its shape.
    let like = match &existing {
        Some(found) => latest_content(&projects, &project_id, &found.id)?,
        None => None,
    };
    let (captured, room_name) = match capture_room_like(&state, &project_id, &room, like.as_ref()) {
        Ok(Some(found)) => found,
        Ok(None) => return Err((StatusCode::NOT_FOUND, "no such room in this project".to_string())),
        Err(e) => return Err(service_error(e)),
    };
    let content = captured.content;
    let items = content.items.len();
    let ffe_taken_at = ffe_taken_at(&state, &project_id, &room.model_id);
    let sheet_room = SheetRoom::from(&room);
    let source = SourceRoom { model_id: room.model_id, room_id: room.room_id, room_name: room_name.clone() };
    let bundle = Bundle {
        sheets: body.sheets,
        type_code_parameter: body.type_code_parameter,
        observations: body.observations,
        rules: None,
        // Choosing this sheet for this room in Revit is the decision to bind it here.
        take_over_sheets: true,
    };
    let mut applied = Applied::default();
    let mut assigned = false;
    let (blueprint, outcome, pending_id) = match existing {
        Some(found) => {
            let pushed = blueprints::push(
                &projects,
                &project_id,
                &found.id,
                PushRequest {
                    room: Some(source),
                    origin: body.origin,
                    note: body.note,
                    bundle: Some(serde_json::to_value(&bundle).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?),
                    content,
                },
            )
            .map_err(to_http)?;
            let pending_id = pushed.last_pending_id;
            (pushed, "pending", Some(pending_id))
        }
        None => {
            let created = blueprints::create(
                &projects,
                &project_id,
                CreateRequest { name, source: Some(source), note: body.note, bundle: None, content },
            )
            .map_err(to_http)?;
            applied = blueprint_bundle::apply(&state, &project_id, &created.id, Some(&sheet_room), &bundle)?;
            assigned = assign_source_room(&projects, &project_id, &created);
            (created, "created", None)
        }
    };
    let status = if outcome == "created" { StatusCode::CREATED } else { StatusCode::ACCEPTED };
    Ok((
        status,
        Json(RevitPushOutcome {
            blueprint_id: blueprint.id,
            name: blueprint.name,
            outcome,
            pending_id,
            room_name,
            skipped: captured.skipped,
            library_sheets: applied.sheets,
            unlinked_sheets: applied.unlinked_sheets,
            tags: applied.tags,
            unlinked_tag_rules: applied.unlinked_tag_rules,
            waiting: pending_id.is_some(),
            assigned_to_source_room: assigned,
            items,
            ffe_taken_at,
        }),
    ))
}
