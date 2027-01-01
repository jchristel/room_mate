//! HTTP handlers for `/rooms`, `/projects`, and validation: thin Axum
//! adapters over `service/`. Each handler extracts its own input form, calls
//! exactly one `service` function, and translates the result into HTTP --
//! `StatusCode`, `Query`, `Path`, `Json` never leak past this file.
//!
//! Ingest (`ingest_rooms` / `ingest_rooms_stream`) is the exception: it has no
//! derive logic worth sharing with the MCP server (which deliberately exposes
//! no ingest -- see `src/bin/mcp.rs`), so it stays here in full.

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncBufReadExt;
use tokio_util::io::StreamReader;

use std::collections::BTreeSet;

use crate::contract::{
    CeilingPayload, DoorModelEnvelope, DoorStreamEnvelope, DoorsUpload, FloorPayload, ModelToShared, Opening, Project,
    Room, RoomBoundary, RoomModelEnvelope, RoomPayload, RoomsUpload, Snapshot, StreamDoor, StreamEnvelope, StreamRoom,
    StreamSurface, Surface, SurfaceStreamEnvelope, SurfaceUploadParts, WallPayload, SUPPORTED_DOOR_SCHEMA,
    SUPPORTED_SCHEMA,
};
use crate::service::adjacency;
use crate::service::areas;
use crate::service::comparison::{self, ComparisonResponse};
use crate::service::connectivity;
use crate::service::field_of_view;
use crate::service::items;
use crate::service::milestones::MilestonesResponse;
use crate::service::projects::{BuildingsResponse, ProjectSummary};
use crate::service::reach;
use crate::service::reference::{ReferenceSnapshotInfo, ReferenceSnapshotList};
use crate::service::routing;
use crate::service::snapshots::{LatestSnapshot, PendingSnapshot, ProjectSnapshotsResponse};
use crate::service::spaces;
use crate::service::stacking;
use crate::service::surfaces::{SurfaceKind, SurfacePayloadKind};
use crate::service::validation::ValidationResponse;
use crate::service::{
    milestones, openings, projects, reference, reports, room_documents, rooms, scope_cursor, snapshots, surfaces,
    validation, ServiceError,
};
use crate::state::{ModelKey, Shared, StreamingSnapshot};
use crate::storage::SnapshotKind;

/// Reject a project/model id that can't safely become a filesystem path
/// component. `FsStore` builds paths as `root/<project_id>/<model_id>` straight
/// from these ids, and the client currently sends the Revit document *title*
/// as the model id — a title containing `/`, `\`, or `..` would be a path
/// traversal out of the storage root. Same startup-loud spirit as settings
/// validation, applied at the ingest trust boundary; shared by both ingest
/// handlers, and the predicate itself (`state::is_path_safe_component`) is
/// shared with the settings API so the two agree on what a safe id is.
fn validate_id(kind: &str, id: &str) -> Result<(), (StatusCode, String)> {
    if !crate::state::is_path_safe_component(id) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{kind} id {id:?} is empty or contains characters unsafe for storage paths"),
        ));
    }
    Ok(())
}

/// Every pre-flight check both ingest routes share, in one place so the
/// buffered and streaming paths can't drift on what gets rejected:
/// - a schema version this server doesn't speak;
/// - a project with no registered settings — rejected rather than lazily
///   accepted, pairing with `assemble_rooms`'s "skip on read" policy: a
///   project must be explicitly onboarded (a settings file registered under
///   its id, or an explicit `is_default` fallback) before it can push at all;
/// - identity ids unsafe as storage path components (`validate_id`);
/// - a `taken_at` that isn't an RFC3339 UTC date-time (`validate_taken_at`).
///
/// Callers resolve a blank `taken_at` (`contract::ensure_taken_at`) BEFORE
/// this runs, so the id checked here is always the one the store will key on.
///
/// Takes already-parsed identity fields (not a payload) so the streaming
/// route can run it from the envelope line alone, before reading any rooms —
/// and so the doors routes can share it despite carrying a different payload
/// type and their own, independently-versioned `supported_schema`.
///
/// **Project-level only.** A push now carries many models, so the per-model half
/// (`validate_id("model", ..)`) moved to `validate_models`, which sees the whole
/// list and can therefore also catch the one fault a single id never could — the
/// same model declared twice.
fn validate_ingest(
    state: &Shared,
    schema_version: u32,
    supported_schema: u32,
    project_id: &str,
    taken_at: &str,
) -> Result<(), (StatusCode, String)> {
    if schema_version != supported_schema {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("schema_version {schema_version} not supported; this server speaks {supported_schema}"),
        ));
    }
    if state.settings().settings_for(project_id).is_none() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("no settings configured for project '{project_id}'"),
        ));
    }
    validate_id("project", project_id)?;
    validate_taken_at(taken_at)
}

/// Check the `models` list a multi-model push declares, and answer with the set
/// of ids so the element loop can reject a line naming a model that isn't there.
///
/// Three faults, all of them producer bugs:
///
/// - **an empty list** — a push exists because a run exported something, so
///   declaring no models at all is the multi-model form of the empty-push fault
///   `reject_empty_rooms` catches per model;
/// - **an unsafe id** — `FsStore` builds paths straight from these, so this is
///   the same trust boundary `validate_id` has always guarded, applied per model;
/// - **a duplicate id** — two blocks claiming one model. Whichever stored last
///   would win and the other's rooms would vanish silently, so it is refused
///   rather than merged: merging would be guessing which of two `levels` lists
///   or `model_to_shared` transforms the producer meant.
///
/// Runs off the envelope line, before any element is read, on the same terms as
/// everything else here: a push that will be refused should cost its producer
/// one line, not the whole upload.
fn validate_models<'a>(ids: impl Iterator<Item = &'a str>) -> Result<BTreeSet<String>, (StatusCode, String)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for id in ids {
        validate_id("model", id)?;
        if !seen.insert(id.to_string()) {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("push declares model {id:?} more than once; each model may appear at most once"),
            ));
        }
    }
    if seen.is_empty() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "push declares no models. A push exists because a run exported at least one document — \
             an empty model list is a producer fault, not an empty run."
                .to_string(),
        ));
    }
    Ok(seen)
}

/// Reject an element line naming a model the envelope never declared.
///
/// The line's `model_id` is what files a room or door under a lineage, so an
/// undeclared one has no `levels`, no `model_to_shared` and no boundary regime
/// to be stored against. Refused rather than invented: a room id is unique only
/// within a model, so quietly filing it anywhere else would resolve against
/// real-looking rooms instead of failing.
fn check_declared(declared: &BTreeSet<String>, model_id: &str) -> Result<(), (StatusCode, String)> {
    if declared.contains(model_id) {
        return Ok(());
    }
    Err((
        StatusCode::BAD_REQUEST,
        format!(
            "element names model {model_id:?}, which this push's envelope does not declare (it declares: {})",
            declared.iter().cloned().collect::<Vec<_>>().join(", ")
        ),
    ))
}

/// A rooms push must carry at least one room.
///
/// **This is a producer fault every time, and it used to be stored in silence.**
/// A push exists because someone ran an export against a document that has rooms
/// in it; a payload with none means the export produced nothing, not that the
/// model is empty. On 2026-08-03 a phase filter that matched nothing sent five
/// consecutive zero-room pushes, and every one was accepted, indexed and served
/// as "this model has no rooms" — the only signal was a person noticing the
/// drawing was blank.
///
/// Deliberately **not** the same as an empty *level*, which is ordinary and
/// stays a first-class state the viewer names ("LEVEL 02 has no rooms"). The
/// distinction is whole-payload versus per-level, and only the first is
/// impossible to arrive at honestly.
///
/// A 422 rather than a quarantine: quarantine exists so a *differently-phased*
/// push can be promoted later (PLAN-phasing D6), and there is nothing here worth
/// promoting. Same reasoning that makes an unphased push a hard reject.
///
/// Doors get no equivalent rule: a model with rooms and no doors is a shell, a
/// pre-fit-out phase, or simply a floor without any — all of them legitimate.
fn reject_empty_rooms(
    room_count: usize,
    project_id: &str,
    model_id: &str,
    phase: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    if room_count > 0 {
        return Ok(());
    }
    // Name the phase, because the filter matching nothing is what this is,
    // nearly every time — and "0 rooms" on its own sends people looking at the
    // server.
    let scope = match phase {
        Some(p) => format!("in phase '{p}'"),
        None => "with no phase declared".to_string(),
    };
    Err((
        StatusCode::UNPROCESSABLE_ENTITY,
        format!(
            "push for {project_id}/{model_id} contains no rooms {scope}. A push with an empty room \
             list is a producer fault, not an empty model — check that the phase filter matched \
             something before pushing."
        ),
    ))
}

/// The snapshot id rule lives in the contract (`validate_snapshot_id`:
/// RFC3339, expressed in UTC); this is just its 422 adapter. The date-time
/// requirement subsumes the old per-character filename-safety checks — no
/// RFC3339 string can contain `/`, `\`, or `..` — and the store still
/// sanitises the one filename-hostile character it does contain (`:`) before
/// filesystem use.
fn validate_taken_at(taken_at: &str) -> Result<(), (StatusCode, String)> {
    crate::contract::validate_snapshot_id(taken_at).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))
}

/// What ingest decided to do with a push once its phase has been checked
/// against the model's lineage.
enum PhaseDecision {
    /// Store it as a normal, live snapshot.
    Accept,
    /// Quarantine it (`put_pending`) and answer 202: the lineage is phased and
    /// this push names a different phase. Carries the lineage's phase so the
    /// response can say what it disagreed with.
    Quarantine { lineage: String },
}

/// Apply the phase half of the ingest contract. The `schema_version` check in
/// `validate_ingest` runs first and catches a stale producer before this is
/// reached; this is what decides between live, quarantined, and refused.
///
/// The full table (PLAN-phasing.md "P3"):
///
/// | pushed | lineage | result |
/// | --- | --- | --- |
/// | none | *any* | 422 — a producer predating phase support |
/// | some | none | accept; `put` records the lineage's phase |
/// | some | some, agree | accept |
/// | some | some, differ | quarantine, 202 |
///
/// **The two failures are deliberately asymmetric.** A differently-phased push
/// is a correct export of a *different* phase — real, filtered data the user may
/// want to switch the model to, so it is kept and made promotable. A push with
/// no phase at all was never filtered by the phase range test, so it is
/// unfiltered mixed-phase content: there is nothing worth activating, and
/// offering to activate it would be offering to corrupt the model. Hence reject,
/// never quarantine.
///
/// Takes the already-normalized phase (`contract::normalize_phase`), so a
/// blank name has collapsed to `None` and reads as the stale-producer case
/// rather than sneaking through as a phase named "".
fn decide_phase(state: &Shared, key: &ModelKey, pushed: Option<&str>) -> Result<PhaseDecision, (StatusCode, String)> {
    let Some(pushed) = pushed else {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "push for {}/{} carries no phase, which indicates an extractor predating phase support; \
                 its elements were never filtered to a phase. Update the extractor.",
                key.project_id, key.model_id
            ),
        ));
    };

    let lineage = state.model_phase(key).map_err(|e| {
        tracing::error!("failed to read lineage phase: {e:#}");
        (StatusCode::INTERNAL_SERVER_ERROR, format!("could not read model phase: {e}"))
    })?;

    match lineage {
        // First phased push to this lineage — `put` records it from the payload.
        None => Ok(PhaseDecision::Accept),
        Some(stored) if crate::contract::phases_agree(Some(pushed), Some(&stored)) => Ok(PhaseDecision::Accept),
        Some(stored) => Ok(PhaseDecision::Quarantine { lineage: stored }),
    }
}

/// Tolerance for the `model_to_shared` rigidity check: the linear part should be
/// a pure rotation (`|det| ≈ 1`). Generous — its only job is to catch a matrix
/// that has silently picked up scale/shear, not to police float noise.
const MODEL_TO_SHARED_DET_TOL: f64 = 1e-6;

/// Warn (never reject) when a push carries a `model_to_shared` whose linear part
/// isn't a pure rotation — a scaled/sheared transform would silently distort
/// placement. This is advisory only -- the underlay is non-load-bearing, and
/// this is "signal, not error": the geometry still stores and renders, so a
/// 422 would be wrong here. A missing transform is the normal
/// un-placed case and warns nothing.
fn warn_on_transform_drift(model_to_shared: Option<&ModelToShared>, project_id: &str, model_id: &str) {
    if let Some(m) = model_to_shared
        && !m.is_rigid(MODEL_TO_SHARED_DET_TOL)
    {
        tracing::warn!(
            "model_to_shared for {project_id}/{model_id} is not a pure rotation \
             (|det| = {:.6}, expected ≈ 1); placement may be distorted",
            m.determinant().abs()
        );
    }
}

/// Revit posts room data here — one push, one or more models. Returns 200 with
/// a per-model summary, or 422 if the payload fails any pre-flight check. A
/// blank/omitted snapshot id is minted server-side first (`ensure_taken_at`);
/// the response always carries the resolved id so the pusher can attach
/// follow-up uploads to it.
///
/// **Every model in one push shares one `taken_at`**, which is a property worth
/// having rather than an implementation detail: it is what makes "these
/// documents were read together" expressible, and before the bucket existed
/// there was no way to say it — N separate pushes got N timestamps minutes
/// apart.
pub async fn ingest_rooms(
    State(state): State<Shared>,
    Json(mut upload): Json<RoomsUpload>,
) -> Result<(StatusCode, Json<IngestResponse>), (StatusCode, String)> {
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut upload.snapshot);
    upload.phase = crate::contract::normalize_phase(upload.phase.as_deref());
    validate_ingest(
        &state,
        upload.schema_version,
        SUPPORTED_SCHEMA,
        &upload.project.id,
        &upload.snapshot.taken_at,
    )?;
    validate_models(upload.models.iter().map(|m| m.envelope.model.id.as_str()))?;

    let mut rooms_by_model: Vec<(String, Vec<Room>)> = upload
        .models
        .iter_mut()
        .map(|m| (m.envelope.model.id.clone(), std::mem::take(&mut m.rooms)))
        .collect();
    let models: Vec<RoomModelEnvelope> = upload.models.into_iter().map(|m| m.envelope).collect();
    let decisions = preflight_rooms(&state, &upload.project.id, upload.phase.as_deref(), &models)?;

    // Through the same sinks the streamed route feeds, one room at a time. This
    // route already holds them all, so it gains nothing from streaming -- what it
    // gains is that there is one storage path, and a buffered snapshot and a
    // streamed one cannot come out different.
    let mut sinks = open_room_sinks(
        &state,
        upload.schema_version,
        &upload.project,
        &upload.snapshot,
        upload.phase.as_deref(),
        models,
        decisions,
    )?;
    for (model_id, rooms) in &mut rooms_by_model {
        let sink = sink_for(&mut sinks, model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for room in rooms.drain(..) {
            sink.push(room)?;
        }
    }
    finish_rooms(
        &state,
        &upload.project,
        upload.phase.as_deref(),
        upload.snapshot.taken_at.clone(),
        snapshot_id_generated,
        sinks,
    )
}

/// Decide every model's fate from the envelope alone, before a single element is
/// read.
///
/// **This is what makes a doomed push cost one line instead of the whole
/// upload**, and it is why the phase decision does not simply live inside
/// `store_rooms`: the streaming route has to be able to answer 422 before it
/// starts reading a body it is going to throw away. Both routes call it, so the
/// buffered path cannot decide anything differently.
///
/// Returns one `PhaseDecision` per model, in declaration order.
fn preflight_rooms(
    state: &Shared,
    project_id: &str,
    phase: Option<&str>,
    models: &[RoomModelEnvelope],
) -> Result<Vec<PhaseDecision>, (StatusCode, String)> {
    models
        .iter()
        .map(|envelope| {
            let key = ModelKey { project_id: project_id.to_string(), model_id: envelope.model.id.clone() };
            let decision = decide_phase(state, &key, phase)?;
            warn_on_transform_drift(envelope.model_to_shared.as_ref(), project_id, &envelope.model.id);
            Ok(decision)
        })
        .collect()
}

/// Decompose a rooms push into one stored snapshot per model, and report each
/// one's outcome.
///
/// Shared by the buffered and streaming routes, on the same terms as
/// `validate_ingest` and `store_or_quarantine`: which transport a producer
/// picked must never change what gets stored, and two copies of the
/// decomposition could drift on the order of the phase check, the empty-rooms
/// check and the store.
///
/// **Every model is decided before any is stored.** A model whose phase
/// disagrees with its lineage is quarantined, which is not a failure and must
/// not stop its siblings; but a model contributing no rooms is a 422, and that
/// one has to fire before anything is written, or a bad push would leave half a
/// run live and half refused.
///
/// Takes the decisions `preflight_rooms` already made rather than making them
/// here, so the streaming route can refuse a doomed push from its envelope line
/// alone.
#[allow(clippy::too_many_arguments)]
fn open_room_sinks<'a>(
    state: &'a Shared,
    schema_version: u32,
    project: &Project,
    snapshot: &Snapshot,
    phase: Option<&str>,
    models: Vec<RoomModelEnvelope>,
    decisions: Vec<PhaseDecision>,
) -> Result<Vec<RoomSink<'a>>, (StatusCode, String)> {
    let mut sinks = Vec::with_capacity(models.len());
    for (envelope, decision) in models.into_iter().zip(decisions) {
        let model_id = envelope.model.id.clone();
        let room_boundary = resolved_boundary(state, &project.id, envelope.room_boundary);
        // The payload with an EMPTY rooms list. For a live model that is the
        // envelope the snapshot's header is written from; for a quarantined one
        // it is the payload its rooms accumulate into.
        let payload = envelope.into_payload(
            schema_version,
            project.clone(),
            snapshot.clone(),
            phase.map(str::to_string),
            Vec::new(),
        );
        let dest = match decision {
            PhaseDecision::Accept => RoomDest::Live(state.open_room_snapshot(&payload).map_err(store_failed)?),
            PhaseDecision::Quarantine { lineage } => RoomDest::Quarantined { payload: Box::new(payload), lineage },
        };
        sinks.push(RoomSink { model_id, room_boundary, dest });
    }
    Ok(sinks)
}

/// Where one model's rooms go while a push is being read.
///
/// **A live model streams; a quarantined one buffers**, and the asymmetry is
/// deliberate rather than an omission. Streaming exists to keep a large payload
/// off the heap on its way to disk, and quarantine is at most one push per
/// model, kept only so a human can promote it. Giving it a streaming path too
/// would mean a second streaming entry point on `SnapshotStore` — a parallel
/// method set, which is what the bytes-at-the-boundary rule exists to prevent —
/// in exchange for memory on the one push nobody is reading.
enum RoomDest<'a> {
    Live(StreamingSnapshot<'a>),
    /// Boxed: a `RoomPayload` is an order of magnitude larger than a writer
    /// handle, and every live model -- the overwhelming majority -- would
    /// otherwise carry that size for a variant it never uses.
    Quarantined {
        payload: Box<RoomPayload>,
        lineage: String,
    },
}

/// One model's destination plus what the response owes about it.
struct RoomSink<'a> {
    model_id: String,
    room_boundary: RoomBoundary,
    dest: RoomDest<'a>,
}

impl RoomSink<'_> {
    /// Take one room. Both routes feed sinks through here, so the buffered and
    /// streamed paths cannot store different things.
    fn push(&mut self, room: Room) -> Result<(), (StatusCode, String)> {
        match &mut self.dest {
            RoomDest::Live(snapshot) => snapshot.push(&room).map_err(store_failed),
            RoomDest::Quarantined { payload, .. } => {
                payload.rooms.push(room);
                Ok(())
            }
        }
    }

    fn count(&self) -> usize {
        match &self.dest {
            RoomDest::Live(snapshot) => snapshot.count(),
            RoomDest::Quarantined { payload, .. } => payload.rooms.len(),
        }
    }
}

/// Check every sink, then publish every sink — and report the push.
///
/// **The two loops are not one loop.** `reject_empty_rooms` can only run once a
/// model's rooms have been counted, which is after writing has begun; doing the
/// check and the commit together would publish the models before the offending
/// one and refuse the rest, leaving half a run live. Checking all of them first
/// means a refusal drops every sink uncommitted, and a dropped sink leaves no
/// trace — see `SnapshotWriter`.
fn finish_rooms(
    state: &Shared,
    project: &Project,
    phase: Option<&str>,
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    sinks: Vec<RoomSink<'_>>,
) -> Result<(StatusCode, Json<IngestResponse>), (StatusCode, String)> {
    for sink in &sinks {
        // A model the envelope declared but that contributed nothing: the
        // producer said it exported this document and then sent none of it.
        reject_empty_rooms(sink.count(), &project.id, &sink.model_id, phase)?;
    }

    let mut results = Vec::with_capacity(sinks.len());
    let mut total = 0usize;
    let mut any_quarantined = false;
    for sink in sinks {
        let count = sink.count();
        total += count;
        let RoomSink { model_id, room_boundary, dest } = sink;
        let key = ModelKey { project_id: project.id.clone(), model_id: model_id.clone() };
        let quarantined = match dest {
            RoomDest::Live(snapshot) => {
                snapshot.commit().map_err(store_failed)?;
                None
            }
            RoomDest::Quarantined { payload, lineage } => {
                let pushed = payload.phase.clone().unwrap_or_default();
                state
                    .set_pending_snapshot(&key, SnapshotKind::Rooms, payload.as_ref())
                    .map_err(store_failed)?;
                tracing::warn!(
                    "quarantined push for {}/{}: phase {:?} disagrees with the model's {:?}",
                    key.project_id,
                    key.model_id,
                    pushed,
                    lineage
                );
                Some(format!(
                    "stored but not live: this push is phase {pushed:?} while the model is {lineage:?}. \
                     A model's phase is fixed once set; activate this push to re-phase the model."
                ))
            }
        };
        any_quarantined |= quarantined.is_some();
        results.push(ModelIngestResult { model_id, room_count: count, room_boundary, quarantined });
    }
    tracing::info!("received {} room(s) across {} model(s)", total, results.len());

    // 202 when *any* model was quarantined: the run as a whole did not go fully
    // live, and a producer that only reads the status must not read that as a
    // clean push. Which models is in `models`.
    let status = if any_quarantined { StatusCode::ACCEPTED } else { StatusCode::OK };
    Ok((
        status,
        Json(IngestResponse {
            accepted: !any_quarantined,
            room_count: total,
            snapshot_taken_at,
            snapshot_id_generated,
            models: results,
        }),
    ))
}

/// A storage failure (unwritable disk, etc.) is a real server error, not a bad
/// request — surface it as 500 rather than swallowing it.
fn store_failed(e: anyhow::Error) -> (StatusCode, String) {
    tracing::error!("failed to store snapshot: {e:#}");
    (StatusCode::INTERNAL_SERVER_ERROR, format!("could not store snapshot: {e}"))
}

/// Find the sink for one element's model. Linear, because a run carries a
/// handful of models and a map would cost more to build than it saves.
fn sink_for<'s, T>(sinks: &'s mut [T], model_id: &str, id_of: impl Fn(&T) -> &str) -> Option<&'s mut T> {
    sinks.iter_mut().find(|s| id_of(s) == model_id)
}

#[derive(Debug, Serialize)]
pub struct IngestResponse {
    /// Whether **every** model in the push went live. False when any was
    /// quarantined — see `models` for which.
    pub accepted: bool,
    /// Rooms stored across the whole push. Kept as a top-level total (rather
    /// than only per model) because it is the number a producer prints, and it
    /// answers the same question it always did: did this run's rooms land.
    pub room_count: usize,
    /// The snapshot id this push was stored under — echoed back (or minted,
    /// see `snapshot_id_generated`) so the pusher can associate follow-up
    /// uploads with this exact snapshot.
    ///
    /// **One id for every model in the push.** See `ingest_rooms`.
    pub snapshot_taken_at: String,
    /// True when the server minted the id above because the payload left it
    /// blank; false when the payload supplied one and the server used it.
    ///
    /// It describes the *id*, not the snapshot: whether a snapshot was stored
    /// is reported by `accepted`/`room_count`. A producer that stamps its own
    /// `taken_at` (as the Revit one always does) therefore sees `false` here
    /// on every successful push.
    pub snapshot_id_generated: bool,

    /// One entry per model the push carried, in declaration order.
    ///
    /// The per-model half of the response, and the reason the top-level fields
    /// above stayed scalars: a producer asking "did my push land" reads
    /// `accepted`, and one asking "what happened to the structural model" reads
    /// this. Collapsing them would have forced the second question through a
    /// total that cannot answer it.
    pub models: Vec<ModelIngestResult>,
}

/// What became of one model inside a multi-model rooms push.
#[derive(Debug, Serialize)]
pub struct ModelIngestResult {
    pub model_id: String,
    pub room_count: usize,

    /// The boundary regime the server **resolved** for this model — what the
    /// model block declared, or, when it declared nothing, what the project's
    /// `[areas] boundary_location` supplied, or finish face.
    ///
    /// Echoed for the same reason `snapshot_taken_at` is: a producer that left
    /// the field off should be able to see what the server assumed on its
    /// behalf, rather than discovering it later in a footprint that came out
    /// the wrong size. The *resolved* value, not the declared one, precisely
    /// because the interesting case is the one the producer did not state.
    ///
    /// Per model, never per push: the regime is one document's Area and Volume
    /// Computations setting, and a run legitimately mixes both.
    pub room_boundary: RoomBoundary,

    /// Why this model was stored but **not** made live, when that happened —
    /// its phase disagrees with the one the model's lineage is fixed to. `None`
    /// on a normal push, and omitted from the JSON entirely so an accepted
    /// entry looks exactly as it always did.
    ///
    /// Its siblings are unaffected: one model disagreeing about phase says
    /// nothing about the rest of the run, so the others still go live and only
    /// the push-level `accepted` turns false.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

/// The regime resolved for one push. An unregistered project cannot reach here
/// (ingest 422s first — see `validate_ingest`), so the `unwrap_or_default`
/// policy is a formality that keeps this total rather than a real fallback.
fn resolved_boundary(state: &Shared, project_id: &str, declared: Option<RoomBoundary>) -> RoomBoundary {
    state
        .settings()
        .settings_for(project_id)
        .map(|b| b.areas.resolve_boundary(declared))
        .unwrap_or(RoomBoundary::FinishFace)
}

/// Streaming ingest for very large models (NDJSON).
/// Reads the request body as a line-delimited stream instead of buffering it
/// whole with `Json<RoomPayload>`, so peak memory is one line, not the entire
/// (possibly >100 MB) payload. Line 1 is the envelope (identity + levels, no
/// rooms); every following line is one `Room`. If `RequestDecompressionLayer`
/// is in front (see `main.rs`), this stream is already the inflated bytes --
/// gzip and streaming compose without either side knowing about the other.
///
/// **Rooms are no longer accumulated.** Each one is written to its model's
/// snapshot as its line is parsed (`SnapshotStore::put_streaming`), so peak
/// memory is one room rather than the whole push -- which used to be the room
/// set *plus* the serialized copy `set_snapshot` made of it, and which the
/// multi-model bucket had made worse by holding a whole run at once.
///
/// One snapshot per model is open at a time, and none of them is visible until
/// `finish_rooms` commits. An early return anywhere below drops the sinks, and a
/// dropped sink leaves no trace -- which matters because the empty-push refusal
/// can only fire *after* rooms have been written.
pub async fn ingest_rooms_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<IngestResponse>), (StatusCode, String)> {
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let envelope_line = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;

    let mut envelope: StreamEnvelope =
        serde_json::from_str(&envelope_line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad envelope: {e}")))?;

    // Same resolve-then-pre-flight as the buffered path -- run as soon as the
    // envelope is parsed, before the (potentially large) room stream is read. A
    // push that will be refused should cost the producer one line, not a
    // hundred megabytes of upload.
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        &state,
        envelope.schema_version,
        SUPPORTED_SCHEMA,
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    let declared = validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;
    let decisions = preflight_rooms(&state, &envelope.project.id, envelope.phase.as_deref(), &envelope.models)?;

    // Open one snapshot per model BEFORE reading any room, so each room can go
    // straight to its model's file as its line is parsed. Nothing any of them
    // wrote becomes visible until `finish_rooms` commits, and an early return
    // anywhere below drops the sinks, which leaves no trace.
    let mut sinks = open_room_sinks(
        &state,
        envelope.schema_version,
        &envelope.project,
        &envelope.snapshot,
        envelope.phase.as_deref(),
        envelope.models,
        decisions,
    )?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue; // tolerate a trailing blank line
        }
        let line: StreamRoom =
            serde_json::from_str(&line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad room line: {e}")))?;
        check_declared(&declared, &line.model_id)?;
        let sink = sink_for(&mut sinks, &line.model_id, |s| s.model_id.as_str())
            .expect("check_declared already refused any model without a sink");
        sink.push(line.room)?;
    }

    finish_rooms(
        &state,
        &envelope.project,
        envelope.phase.as_deref(),
        envelope.snapshot.taken_at.clone(),
        snapshot_id_generated,
        sinks,
    )
}

/// The doors half of the ingest contract: the one check a doors push has that a
/// rooms push does not, applied after `validate_ingest` and before anything is
/// stored.
///
/// **The phase must match the lineage, and disagreement is refused.** This is
/// where doors deliberately diverge from rooms. A rooms push that disagrees is
/// quarantined and promotable, because promotion is how a model re-phases
/// (PLAN-phasing.md "D6"). A doors push has no such story: promoting it would
/// move the lineage's phase while every rooms snapshot stayed on the old one,
/// stranding the very rooms its references point at. There is nothing worth
/// activating, so — like an unphased push — it is refused outright.
///
/// A doors push naming **no** phase is refused for the same reason a rooms one
/// is: its doors were never filtered by the phase range test, so they are
/// unfiltered mixed-phase content.
///
/// A lineage with **no** phase yet accepts the push and is phased by it, exactly
/// as a first phased rooms push would — including when the doors arrive *first*
/// and there are no rooms behind them yet. That is now an ordinary order rather
/// than a leftover: see below.
///
/// ## The rooms gate that used to be here, and why it is gone
///
/// This function used to refuse a doors push to a model with no rooms snapshot,
/// on the reasoning that `from_room`/`to_room` are `Room.id`s and room ids are
/// unique only within a model, so such a push stores references nothing can
/// resolve. That reasoning was sound while the *only* answer to "which room does
/// this door belong to" was the id the export carried.
///
/// It stops holding once the server resolves a door's rooms itself, from the
/// door's own position and the project's rooms. The question the gate asked —
/// "can these references resolve **now**?" — has a legitimate answer of "not
/// yet", because rooms may arrive in a later push or in a sibling model, and
/// refusing means refusing data that becomes resolvable the moment they do.
///
/// It was also the only place in this codebase where an unresolved
/// cross-reference was an *error* rather than a reported state, against the
/// "signal, not error" rule everything else here follows. Removing it makes the
/// server more consistent, not less strict — the check did not disappear, it
/// moved to `service::validation::opening_report`, where it can be re-answered
/// every time the data changes instead of once, at the moment of the push, on
/// the least information anyone will ever have. That report now distinguishes a
/// model whose rooms have not arrived (**pending** — expected, not a finding)
/// from a reference that names a room its model does not have (**dangling** — a
/// finding), which is the distinction this gate could not make at all.
fn check_opening_ingest(
    state: &Shared,
    kind: SnapshotKind,
    key: &ModelKey,
    pushed: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    let label = kind.label();
    let Some(pushed) = pushed else {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{label} push for {}/{} carries no phase, which indicates an extractor predating phase support;                  its {label} were never filtered to a phase. Update the extractor.",
                key.project_id, key.model_id
            ),
        ));
    };

    let lineage = state.model_phase(key).map_err(|e| {
        tracing::error!("failed to read lineage phase: {e:#}");
        (StatusCode::INTERNAL_SERVER_ERROR, format!("could not read model phase: {e}"))
    })?;
    match lineage {
        None => Ok(()),
        Some(stored) if crate::contract::phases_agree(Some(pushed), Some(&stored)) => Ok(()),
        Some(stored) => Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "{label} push for {}/{} is phase {pushed:?} while the model is {stored:?}.                  Unlike a rooms push, a disagreeing {label} push is not quarantined: activating it would                  re-phase the model while its rooms stayed on {stored:?}, leaving these {label}' room                  references pointing at rooms from another phase. Re-phase the model with a rooms push                  first, then push its {label}.",
                key.project_id, key.model_id
            ),
        )),
    }
}

#[derive(Debug, Serialize)]
pub struct DoorIngestResponse {
    /// Always true on a 200 — a doors push has no quarantine branch, so it
    /// either stored every model or answered an error. Kept as a field anyway,
    /// in lockstep with `IngestResponse`, so a producer reads both responses the
    /// same way rather than remembering which entity can be half-accepted.
    pub accepted: bool,
    /// Doors stored across the whole push.
    pub door_count: usize,
    /// The snapshot id this push was stored under — echoed back (or minted) on
    /// the same terms as `IngestResponse::snapshot_taken_at`, and shared by
    /// every model in the push.
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    /// One entry per model the push carried, in declaration order.
    pub models: Vec<DoorModelIngestResult>,
}

/// What became of one model inside a multi-model doors push.
///
/// Shorter than `ModelIngestResult` by exactly the two fields doors have no
/// answer for: there is no boundary regime on a doors push, and no quarantine.
#[derive(Debug, Serialize)]
pub struct DoorModelIngestResult {
    pub model_id: String,
    pub door_count: usize,
}

/// Revit posts door data here — one push, one or more models. Mirrors
/// `ingest_rooms`: same envelope resolution, same pre-flight, same
/// decomposition into one stored snapshot per model, plus `check_doors_ingest`.
///
/// **There is no quarantine branch and so no 202**, unlike rooms: a doors push
/// either goes live or is refused. See `check_doors_ingest` for why.
pub async fn ingest_doors(
    State(state): State<Shared>,
    Json(mut upload): Json<DoorsUpload>,
) -> Result<(StatusCode, Json<DoorIngestResponse>), (StatusCode, String)> {
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut upload.snapshot);
    upload.phase = crate::contract::normalize_phase(upload.phase.as_deref());
    validate_ingest(
        &state,
        upload.schema_version,
        SUPPORTED_DOOR_SCHEMA,
        &upload.project.id,
        &upload.snapshot.taken_at,
    )?;
    validate_models(upload.models.iter().map(|m| m.envelope.model.id.as_str()))?;

    let mut doors_by_model: Vec<(String, Vec<Opening>)> = upload
        .models
        .iter_mut()
        .map(|m| (m.envelope.model.id.clone(), std::mem::take(&mut m.doors)))
        .collect();
    let models: Vec<DoorModelEnvelope> = upload.models.into_iter().map(|m| m.envelope).collect();
    preflight_openings(
        &state,
        SnapshotKind::Doors,
        &upload.project.id,
        upload.phase.as_deref(),
        models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    // Through the same sinks the streamed route feeds -- see the rooms half of
    // this pair for why the buffered route goes through them too.
    let payloads: Vec<(String, crate::contract::DoorPayload)> = models
        .into_iter()
        .map(|m| {
            let id = m.model.id.clone();
            let payload = m.into_payload(
                upload.schema_version,
                upload.project.clone(),
                upload.snapshot.clone(),
                upload.phase.clone(),
                Vec::new(),
            );
            (id, payload)
        })
        .collect();
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Doors, payloads)?;
    for (model_id, doors) in &mut doors_by_model {
        let sink = sink_for(&mut sinks, model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for door in doors.drain(..) {
            sink.push(&door)?;
        }
    }
    let outcome = finish_openings(sinks, "door")?;
    Ok(door_ingest_response(upload.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

/// Name a finished push for the doors wire shape.
fn door_ingest_response(
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    outcome: IngestOutcome,
) -> (StatusCode, Json<DoorIngestResponse>) {
    (
        StatusCode::OK,
        Json(DoorIngestResponse {
            accepted: true,
            door_count: outcome.total,
            snapshot_taken_at,
            snapshot_id_generated,
            models: outcome
                .per_model
                .into_iter()
                .map(|(model_id, door_count)| DoorModelIngestResult { model_id, door_count })
                .collect(),
        }),
    )
}

/// The doors counterpart of `preflight_rooms`: every refusal a doors push can
/// earn, decided from the envelope line before any door is read.
///
/// Answers nothing, unlike the rooms version — a doors push has no quarantine
/// branch, so there is no per-model decision to carry forward, only a refusal or
/// silence.
fn preflight_openings(
    state: &Shared,
    kind: SnapshotKind,
    project_id: &str,
    phase: Option<&str>,
    models: impl Iterator<Item = (String, Option<ModelToShared>)>,
) -> Result<(), (StatusCode, String)> {
    for (model_id, transform) in models {
        let key = ModelKey { project_id: project_id.to_string(), model_id: model_id.clone() };
        check_opening_ingest(state, kind, &key, phase)?;
        warn_on_transform_drift(transform.as_ref(), project_id, &model_id);
    }
    Ok(())
}

/// Open one streamed snapshot per model — the doors counterpart of
/// `open_room_sinks`, and shorter by exactly the two things doors have no answer
/// for: there is no boundary regime on a doors push, and no quarantine, so every
/// sink is live.
///
/// `preflight_doors` has already refused anything refusable, from the envelope
/// line alone.
fn open_opening_sinks<'a, P: crate::contract::SnapshotEnvelope + Serialize>(
    state: &'a Shared,
    kind: SnapshotKind,
    payloads: Vec<(String, P)>,
) -> Result<Vec<OpeningSink<'a>>, (StatusCode, String)> {
    let mut sinks = Vec::with_capacity(payloads.len());
    for (model_id, payload) in payloads {
        let snapshot = state.open_opening_snapshot(kind, &payload).map_err(store_failed)?;
        sinks.push(OpeningSink { model_id, snapshot });
    }
    Ok(sinks)
}

/// Where one model's openings go while a push is being read. One type for both
/// entities: a sink is a model id and a byte stream, and neither depends on
/// which kind is flowing through it.
struct OpeningSink<'a> {
    model_id: String,
    snapshot: StreamingSnapshot<'a>,
}

impl OpeningSink<'_> {
    /// Generic over the element, so the same sink carries an `Opening` or an
    /// `Item`. A sink is a model id and a byte stream; what flows through it was
    /// never its business, and the store's boundary is bytes either way.
    fn push<T: Serialize>(&mut self, element: &T) -> Result<(), (StatusCode, String)> {
        self.snapshot.push(element).map_err(store_failed)
    }
}

/// What a finished push amounts to, before it is named for an entity.
///
/// The wire responses differ -- a doors push answers `door_count` and a windows
/// push `window_count` -- so `finish_openings` produces this and each handler
/// names it. The same split as `Assembled` on the read side, for the same
/// reason: share everything except what would change a serde key.
struct IngestOutcome {
    total: usize,
    per_model: Vec<(String, usize)>,
}

/// Publish every model's doors and report the push.
///
/// **A model that contributed no doors is still committed**, which is where this
/// deliberately parts company with `finish_rooms`. A rooms push carrying an empty
/// model is a producer fault, because a document with no rooms is not something
/// anyone exports; a model with rooms and no doors is a shell, a pre-fit-out
/// phase, or simply a floor without any. The server cannot tell that from a
/// broken export and does not try — the producer refuses a doorless *run*, which
/// is a question only it can answer.
///
/// So there is no check-then-commit split here: nothing can refuse at this
/// point, and one loop is the honest shape.
fn finish_openings(sinks: Vec<OpeningSink<'_>>, label: &str) -> Result<IngestOutcome, (StatusCode, String)> {
    let mut per_model = Vec::with_capacity(sinks.len());
    let mut total = 0usize;
    for sink in sinks {
        let count = sink.snapshot.count();
        total += count;
        sink.snapshot.commit().map_err(store_failed)?;
        per_model.push((sink.model_id, count));
    }
    tracing::info!("received {} {}(s) across {} model(s)", total, label, per_model.len());
    Ok(IngestOutcome { total, per_model })
}

/// Streaming doors ingest (NDJSON), the counterpart to `ingest_rooms_stream`:
/// line 1 is the envelope, every following line is one `Opening`.
///
/// Doors are far fewer than rooms per model, so this is not load-bearing the way
/// the rooms stream is. It exists so a producer can use one transport for both
/// pushes rather than branching per entity — and so the two paths stay provably
/// equivalent, which the tests assert.
pub async fn ingest_doors_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<DoorIngestResponse>), (StatusCode, String)> {
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let envelope_line = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;

    let mut envelope: DoorStreamEnvelope =
        serde_json::from_str(&envelope_line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad envelope: {e}")))?;

    // Decided from the envelope alone, before a single door line is read — a
    // push that will be refused should cost the producer one line.
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        &state,
        envelope.schema_version,
        SUPPORTED_DOOR_SCHEMA,
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    let declared = validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;
    preflight_openings(
        &state,
        SnapshotKind::Doors,
        &envelope.project.id,
        envelope.phase.as_deref(),
        envelope.models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let payloads: Vec<(String, crate::contract::DoorPayload)> = envelope
        .models
        .into_iter()
        .map(|m| {
            let id = m.model.id.clone();
            let payload = m.into_payload(
                envelope.schema_version,
                envelope.project.clone(),
                envelope.snapshot.clone(),
                envelope.phase.clone(),
                Vec::new(),
            );
            (id, payload)
        })
        .collect();
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Doors, payloads)?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue; // tolerate a trailing blank line
        }
        let line: StreamDoor =
            serde_json::from_str(&line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad door line: {e}")))?;
        check_declared(&declared, &line.model_id)?;
        let sink = sink_for(&mut sinks, &line.model_id, |s| s.model_id.as_str())
            .expect("check_declared already refused any model without a sink");
        sink.push(&line.door)?;
    }

    let outcome = finish_openings(sinks, "door")?;
    Ok(door_ingest_response(envelope.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

// ---------- windows ingest ----------
//
// The windows half of every pair above. What is NOT repeated here is the point:
// the phase gate, the sinks, the commit and the transform-drift warning are the
// same functions the doors routes call, parameterised by `SnapshotKind`. What IS
// repeated is the wire naming -- `window_count` where doors say `door_count` --
// because that is a serde key, and a shared response type could carry only one
// of them.

#[derive(Debug, Serialize)]
pub struct WindowIngestResponse {
    /// Always true on a 200 -- a windows push has no quarantine branch, so it
    /// either stored every model or answered an error. Kept in lockstep with
    /// the other two so a producer reads all three responses the same way.
    pub accepted: bool,
    /// Windows stored across the whole push.
    pub window_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<WindowModelIngestResult>,
}

/// What became of one model inside a multi-model windows push.
#[derive(Debug, Serialize)]
pub struct WindowModelIngestResult {
    pub model_id: String,
    pub window_count: usize,
}

/// Name a finished push for the windows wire shape.
fn window_ingest_response(
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    outcome: IngestOutcome,
) -> (StatusCode, Json<WindowIngestResponse>) {
    (
        StatusCode::OK,
        Json(WindowIngestResponse {
            accepted: true,
            window_count: outcome.total,
            snapshot_taken_at,
            snapshot_id_generated,
            models: outcome
                .per_model
                .into_iter()
                .map(|(model_id, window_count)| WindowModelIngestResult { model_id, window_count })
                .collect(),
        }),
    )
}

/// Build one empty payload per model, ready to stream windows into.
fn window_payloads(
    schema_version: u32,
    project: &Project,
    snapshot: &Snapshot,
    phase: Option<&str>,
    models: Vec<crate::contract::WindowModelEnvelope>,
) -> Vec<(String, crate::contract::WindowPayload)> {
    models
        .into_iter()
        .map(|m| {
            let id = m.model.id.clone();
            let payload = m.into_payload(
                schema_version,
                project.clone(),
                snapshot.clone(),
                phase.map(str::to_string),
                Vec::new(),
            );
            (id, payload)
        })
        .collect()
}

/// What a finished FF&E push amounts to on the wire.
///
/// A fourth response type for the reason there is a fourth envelope: the count's
/// key is per entity and every producer reads it by name. `IngestOutcome` is the
/// shared part.
#[derive(Debug, Serialize)]
pub struct FfeIngestResponse {
    /// Always true on a 200 -- an FF&E push has no quarantine branch, so it
    /// either stored every model or answered an error.
    pub accepted: bool,
    /// Items stored across the whole push. **Components included**: the server
    /// stores what it was sent and `[ffe] nested_components` decides at read
    /// time, so this counts the push rather than what a reader will see.
    pub ffe_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<FfeModelIngestResult>,
}

/// What became of one model inside a multi-model FF&E push.
#[derive(Debug, Serialize)]
pub struct FfeModelIngestResult {
    pub model_id: String,
    pub ffe_count: usize,
}

/// Name a finished push for the FF&E wire shape.
fn ffe_ingest_response(
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    outcome: IngestOutcome,
) -> (StatusCode, Json<FfeIngestResponse>) {
    (
        StatusCode::OK,
        Json(FfeIngestResponse {
            accepted: true,
            ffe_count: outcome.total,
            snapshot_taken_at,
            snapshot_id_generated,
            models: outcome
                .per_model
                .into_iter()
                .map(|(model_id, ffe_count)| FfeModelIngestResult { model_id, ffe_count })
                .collect(),
        }),
    )
}

/// Build one empty payload per model, ready to stream items into.
fn ffe_payloads(
    schema_version: u32,
    project: &Project,
    snapshot: &Snapshot,
    phase: Option<&str>,
    models: Vec<crate::contract::FfeModelEnvelope>,
) -> Vec<(String, crate::contract::FfePayload)> {
    models
        .into_iter()
        .map(|m| {
            let id = m.model.id.clone();
            let payload = m.into_payload(
                schema_version,
                project.clone(),
                snapshot.clone(),
                phase.map(str::to_string),
                Vec::new(),
            );
            (id, payload)
        })
        .collect()
}

/// Revit posts FF&E data here -- one push, one or more models.
///
/// **No quarantine branch and so no 202**, the doors rule for the doors reason:
/// activating a disagreeing push would re-phase the model while its rooms stayed
/// behind. See `check_opening_ingest`, which is named for openings and is not
/// about them -- it is the phase gate every non-rooms entity shares.
///
/// **An empty FF&E list is accepted.** A model with rooms and no furniture is
/// ordinary -- a shell, a base-build package, a plantroom level -- and the server
/// cannot tell that from a broken export. The producer refuses an empty *run*,
/// which only it can answer because only it knows how many the export held.
///
/// **Components are stored, not filtered.** 179 of 647 House A instances are
/// components of another instance; they arrive, they are counted here, and
/// `[ffe] nested_components` decides at read time whether a reader sees them.
/// That is the one place FF&E deliberately parts company with doors, where
/// `nested_opening_ids` drops a leaf at the producer -- see
/// `settings::NestedComponents` for why the same answer would be wrong here.
pub async fn ingest_ffe(
    State(state): State<Shared>,
    Json(mut upload): Json<crate::contract::FfeUpload>,
) -> Result<(StatusCode, Json<FfeIngestResponse>), (StatusCode, String)> {
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut upload.snapshot);
    upload.phase = crate::contract::normalize_phase(upload.phase.as_deref());
    validate_ingest(
        &state,
        upload.schema_version,
        crate::contract::SUPPORTED_FFE_SCHEMA,
        &upload.project.id,
        &upload.snapshot.taken_at,
    )?;
    validate_models(upload.models.iter().map(|m| m.envelope.model.id.as_str()))?;

    let mut items_by_model: Vec<(String, Vec<crate::contract::Item>)> = upload
        .models
        .iter_mut()
        .map(|m| (m.envelope.model.id.clone(), std::mem::take(&mut m.ffe)))
        .collect();
    let models: Vec<crate::contract::FfeModelEnvelope> = upload.models.into_iter().map(|m| m.envelope).collect();
    preflight_openings(
        &state,
        SnapshotKind::Ffe,
        &upload.project.id,
        upload.phase.as_deref(),
        models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let payloads =
        ffe_payloads(upload.schema_version, &upload.project, &upload.snapshot, upload.phase.as_deref(), models);
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Ffe, payloads)?;
    for (model_id, items) in &mut items_by_model {
        let sink = sink_for(&mut sinks, model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for item in items.drain(..) {
            sink.push(&item)?;
        }
    }
    let outcome = finish_openings(sinks, "item")?;
    Ok(ffe_ingest_response(upload.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

/// Streaming FF&E ingest (NDJSON): line 1 is the envelope, every following line
/// is one `Item` tagged with its model id.
///
/// **Load-bearing here in a way it is not for openings.** A doors push is tens of
/// elements per model; House A alone holds 644 items across nine categories, and
/// that is a house. The buffered path stays for small manual pushes and fixture
/// generation, and the tests assert the two produce the same snapshot.
pub async fn ingest_ffe_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<FfeIngestResponse>), (StatusCode, String)> {
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let first = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;
    let mut envelope: crate::contract::FfeStreamEnvelope =
        serde_json::from_str(&first).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad envelope line: {e}")))?;

    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        &state,
        envelope.schema_version,
        crate::contract::SUPPORTED_FFE_SCHEMA,
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    let declared = validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;
    preflight_openings(
        &state,
        SnapshotKind::Ffe,
        &envelope.project.id,
        envelope.phase.as_deref(),
        envelope.models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let payloads = ffe_payloads(
        envelope.schema_version,
        &envelope.project,
        &envelope.snapshot,
        envelope.phase.as_deref(),
        envelope.models,
    );
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Ffe, payloads)?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue; // tolerate a trailing blank line
        }
        let line: crate::contract::StreamItem =
            serde_json::from_str(&line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad item line: {e}")))?;
        check_declared(&declared, &line.model_id)?;
        let sink = sink_for(&mut sinks, &line.model_id, |s| s.model_id.as_str())
            .expect("check_declared already refused any model without a sink");
        sink.push(&line.item)?;
    }

    let outcome = finish_openings(sinks, "item")?;
    Ok(ffe_ingest_response(envelope.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

/// One model's outcome on a spaces push.
#[derive(Debug, Serialize)]
pub struct SpaceModelIngestResult {
    pub model_id: String,
    pub space_count: usize,
    /// Set when this model's push was quarantined rather than made live, with
    /// the reason. `None` is the ordinary case. Present here and absent from
    /// `FfeModelIngestResult` because spaces quarantine and openings do not --
    /// see `preflight_spaces`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

/// What a spaces push answers with.
#[derive(Debug, Serialize)]
pub struct SpaceIngestResponse {
    /// False when any model was quarantined, in lockstep with the 202.
    pub accepted: bool,
    pub space_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<SpaceModelIngestResult>,
}

/// Where one model's spaces go while a push is being read -- the spaces
/// counterpart of `RoomDest`, and it exists for the same reason: **a live model
/// streams, a quarantined one buffers.** Streaming keeps a large payload off the
/// heap on its way to disk; quarantine is at most one push per model, kept only
/// so a human can promote it.
enum SpaceDest<'a> {
    Live(StreamingSnapshot<'a>),
    /// Boxed for `RoomDest::Quarantined`'s reason: the payload is an order of
    /// magnitude larger than a writer handle, and the overwhelming majority of
    /// models never use this variant.
    Quarantined {
        payload: Box<crate::contract::SpacePayload>,
        lineage: String,
    },
}

struct SpaceSink<'a> {
    model_id: String,
    dest: SpaceDest<'a>,
}

impl SpaceSink<'_> {
    /// Take one space. Both routes feed sinks through here, so the buffered and
    /// streamed paths cannot store different things.
    fn push(&mut self, space: Room) -> Result<(), (StatusCode, String)> {
        match &mut self.dest {
            SpaceDest::Live(snapshot) => snapshot.push(&space).map_err(store_failed),
            SpaceDest::Quarantined { payload, .. } => {
                payload.spaces.push(space);
                Ok(())
            }
        }
    }

    fn count(&self) -> usize {
        match &self.dest {
            SpaceDest::Live(snapshot) => snapshot.count(),
            SpaceDest::Quarantined { payload, .. } => payload.spaces.len(),
        }
    }
}

/// The phase half of the spaces ingest contract.
///
/// **Deliberately `decide_phase` -- the ROOMS rule -- and not
/// `check_opening_ingest`.** The openings check refuses a disagreeing push, and
/// its message states the reason: activating it would re-phase the model while
/// its rooms stayed behind, stranding the rooms an opening's `from_room` /
/// `to_room` resolve against. **A space carries no room id.** It matches a room
/// by a user-chosen key, project-wide and across models, so promoting a spaces
/// push strands nothing.
///
/// Refusing would also trap a real project rather than merely being pedantic. A
/// services model usually holds no rooms at all, so "re-phase the model with a
/// rooms push first" -- the escape hatch the openings message offers -- is not
/// one it has: its lineage would be fixed on whatever phase reached it first,
/// permanently. Disciplines disagree on the phase name (one model may keep nearly all its
/// spaces in `Future` while its siblings use `New Construction`), and the push phase is one per run.
///
/// An unphased push stays a 422 for every entity, unchanged: it was never
/// filtered, so there is nothing worth activating.
fn preflight_spaces(
    state: &Shared,
    project_id: &str,
    phase: Option<&str>,
    models: impl Iterator<Item = (String, Option<ModelToShared>)>,
) -> Result<Vec<PhaseDecision>, (StatusCode, String)> {
    let mut decisions = Vec::new();
    for (model_id, transform) in models {
        let key = ModelKey { project_id: project_id.to_string(), model_id: model_id.clone() };
        decisions.push(decide_phase(state, &key, phase)?);
        warn_on_transform_drift(transform.as_ref(), project_id, &model_id);
    }
    Ok(decisions)
}

/// Open one sink per model, live or quarantined, from the decisions
/// `preflight_spaces` already made.
///
/// **Every model is decided before any is stored**, as on the rooms path. What
/// is deliberately absent is the second loop rooms needs: there is no
/// `reject_empty_rooms` equivalent, because an empty spaces push is the finding
/// rather than a fault, so nothing has to be checked after counting.
fn open_space_sinks<'a>(
    state: &'a Shared,
    schema_version: u32,
    project: &Project,
    snapshot: &Snapshot,
    phase: Option<&str>,
    models: Vec<crate::contract::SpaceModelEnvelope>,
    decisions: Vec<PhaseDecision>,
) -> Result<Vec<SpaceSink<'a>>, (StatusCode, String)> {
    let mut sinks = Vec::with_capacity(models.len());
    for (envelope, decision) in models.into_iter().zip(decisions) {
        let model_id = envelope.model.id.clone();
        let payload = envelope.into_payload(
            schema_version,
            project.clone(),
            snapshot.clone(),
            phase.map(str::to_string),
            Vec::new(),
        );
        let dest = match decision {
            PhaseDecision::Accept => {
                SpaceDest::Live(state.open_opening_snapshot(SnapshotKind::Spaces, &payload).map_err(store_failed)?)
            }
            PhaseDecision::Quarantine { lineage } => SpaceDest::Quarantined { payload: Box::new(payload), lineage },
        };
        sinks.push(SpaceSink { model_id, dest });
    }
    Ok(sinks)
}

/// Commit every sink and report the push.
fn finish_spaces(
    state: &Shared,
    project: &Project,
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    sinks: Vec<SpaceSink<'_>>,
) -> Result<(StatusCode, Json<SpaceIngestResponse>), (StatusCode, String)> {
    let mut results = Vec::with_capacity(sinks.len());
    let mut total = 0usize;
    let mut any_quarantined = false;
    for sink in sinks {
        let count = sink.count();
        total += count;
        let SpaceSink { model_id, dest } = sink;
        let key = ModelKey { project_id: project.id.clone(), model_id: model_id.clone() };
        let quarantined = match dest {
            SpaceDest::Live(snapshot) => {
                snapshot.commit().map_err(store_failed)?;
                None
            }
            SpaceDest::Quarantined { payload, lineage } => {
                let pushed = payload.phase.clone().unwrap_or_default();
                state
                    .set_pending_snapshot(&key, SnapshotKind::Spaces, payload.as_ref())
                    .map_err(store_failed)?;
                tracing::warn!(
                    "quarantined spaces push for {}/{}: phase {:?} disagrees with the model's {:?}",
                    key.project_id,
                    key.model_id,
                    pushed,
                    lineage
                );
                Some(format!(
                    "stored but not live: this push is phase {pushed:?} while the model is {lineage:?}. \
                     A model's phase is fixed once set; activate this push to re-phase the model."
                ))
            }
        };
        any_quarantined |= quarantined.is_some();
        results.push(SpaceModelIngestResult { model_id, space_count: count, quarantined });
    }
    tracing::info!("received {} space(s) across {} model(s)", total, results.len());

    let status = if any_quarantined { StatusCode::ACCEPTED } else { StatusCode::OK };
    Ok((
        status,
        Json(SpaceIngestResponse {
            accepted: !any_quarantined,
            space_count: total,
            snapshot_taken_at,
            snapshot_id_generated,
            models: results,
        }),
    ))
}

/// Revit posts space data here -- one push, one or more models.
///
/// **An empty spaces list is accepted, and unlike every other entity that is the
/// point rather than a tolerance.** `reject_empty_rooms` exists because a rooms
/// push happens when someone exported a document that has rooms in it, so an
/// empty one is a producer fault. Here "this services model was audited and
/// holds no spaces" is the finding the entity was built to report, and it is a
/// different fact from "this model was never pushed" -- which is exactly the
/// pending-versus-dangling distinction `opening_report` draws, on another axis.
pub async fn ingest_spaces(
    State(state): State<Shared>,
    Json(mut upload): Json<crate::contract::SpacesUpload>,
) -> Result<(StatusCode, Json<SpaceIngestResponse>), (StatusCode, String)> {
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut upload.snapshot);
    upload.phase = crate::contract::normalize_phase(upload.phase.as_deref());
    validate_ingest(
        &state,
        upload.schema_version,
        crate::contract::SUPPORTED_SPACE_SCHEMA,
        &upload.project.id,
        &upload.snapshot.taken_at,
    )?;
    validate_models(upload.models.iter().map(|m| m.envelope.model.id.as_str()))?;

    let mut spaces_by_model: Vec<(String, Vec<Room>)> = upload
        .models
        .iter_mut()
        .map(|m| (m.envelope.model.id.clone(), std::mem::take(&mut m.spaces)))
        .collect();
    let models: Vec<crate::contract::SpaceModelEnvelope> = upload.models.into_iter().map(|m| m.envelope).collect();
    let decisions = preflight_spaces(
        &state,
        &upload.project.id,
        upload.phase.as_deref(),
        models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let mut sinks = open_space_sinks(
        &state,
        upload.schema_version,
        &upload.project,
        &upload.snapshot,
        upload.phase.as_deref(),
        models,
        decisions,
    )?;
    for (model_id, spaces) in &mut spaces_by_model {
        let sink = sink_for(&mut sinks, model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for space in spaces.drain(..) {
            sink.push(space)?;
        }
    }
    finish_spaces(&state, &upload.project, upload.snapshot.taken_at.clone(), snapshot_id_generated, sinks)
}

/// Streaming NDJSON spaces ingest -- `ingest_spaces` for a push too large to
/// buffer: a federated project's services models carry thousands of spaces, which is what this
/// route is for.
pub async fn ingest_spaces_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<SpaceIngestResponse>), (StatusCode, String)> {
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let first = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;
    let mut envelope: crate::contract::SpaceStreamEnvelope =
        serde_json::from_str(&first).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad envelope line: {e}")))?;

    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        &state,
        envelope.schema_version,
        crate::contract::SUPPORTED_SPACE_SCHEMA,
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    let declared = validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;
    let decisions = preflight_spaces(
        &state,
        &envelope.project.id,
        envelope.phase.as_deref(),
        envelope.models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let mut sinks = open_space_sinks(
        &state,
        envelope.schema_version,
        &envelope.project,
        &envelope.snapshot,
        envelope.phase.as_deref(),
        envelope.models,
        decisions,
    )?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue; // tolerate a trailing blank line
        }
        let line: crate::contract::StreamSpace =
            serde_json::from_str(&line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad space line: {e}")))?;
        check_declared(&declared, &line.model_id)?;
        let sink = sink_for(&mut sinks, &line.model_id, |s| s.model_id.as_str())
            .expect("check_declared already refused any model without a sink");
        sink.push(line.space)?;
    }

    finish_spaces(
        &state,
        &envelope.project,
        envelope.snapshot.taken_at.clone(),
        snapshot_id_generated,
        sinks,
    )
}

/// Revit posts window data here -- one push, one or more models.
///
/// **No quarantine branch and so no 202**, the doors rule for the doors reason:
/// activating a disagreeing push would re-phase the model while its rooms stayed
/// behind. See `check_opening_ingest`.
///
/// **An empty windows list is accepted**, exactly as an empty doors list is. A
/// model with rooms and no windows is a legitimate state -- a service core, an
/// internal floor -- and the server cannot tell that from a broken export. The
/// producer refuses a windowless *run*, which is the question only it can
/// answer because only it knows how many the export held.
pub async fn ingest_windows(
    State(state): State<Shared>,
    Json(mut upload): Json<crate::contract::WindowsUpload>,
) -> Result<(StatusCode, Json<WindowIngestResponse>), (StatusCode, String)> {
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut upload.snapshot);
    upload.phase = crate::contract::normalize_phase(upload.phase.as_deref());
    validate_ingest(
        &state,
        upload.schema_version,
        crate::contract::SUPPORTED_WINDOW_SCHEMA,
        &upload.project.id,
        &upload.snapshot.taken_at,
    )?;
    validate_models(upload.models.iter().map(|m| m.envelope.model.id.as_str()))?;

    let mut windows_by_model: Vec<(String, Vec<Opening>)> = upload
        .models
        .iter_mut()
        .map(|m| (m.envelope.model.id.clone(), std::mem::take(&mut m.windows)))
        .collect();
    let models: Vec<crate::contract::WindowModelEnvelope> = upload.models.into_iter().map(|m| m.envelope).collect();
    preflight_openings(
        &state,
        SnapshotKind::Windows,
        &upload.project.id,
        upload.phase.as_deref(),
        models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let payloads =
        window_payloads(upload.schema_version, &upload.project, &upload.snapshot, upload.phase.as_deref(), models);
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Windows, payloads)?;
    for (model_id, windows) in &mut windows_by_model {
        let sink = sink_for(&mut sinks, model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for window in windows.drain(..) {
            sink.push(&window)?;
        }
    }
    let outcome = finish_openings(sinks, "window")?;
    Ok(window_ingest_response(upload.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

/// Streaming windows ingest (NDJSON): line 1 is the envelope, every following
/// line is one `Opening` tagged with its model id.
///
/// Exists so a producer uses one transport for every entity rather than
/// branching per push, and so the buffered and streamed paths stay provably
/// equivalent -- which the tests assert, as they do for doors.
pub async fn ingest_windows_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<WindowIngestResponse>), (StatusCode, String)> {
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let first = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;
    let mut envelope: crate::contract::WindowStreamEnvelope =
        serde_json::from_str(&first).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad envelope line: {e}")))?;

    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        &state,
        envelope.schema_version,
        crate::contract::SUPPORTED_WINDOW_SCHEMA,
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    let declared = validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;
    preflight_openings(
        &state,
        SnapshotKind::Windows,
        &envelope.project.id,
        envelope.phase.as_deref(),
        envelope.models.iter().map(|m| (m.model.id.clone(), m.model_to_shared)),
    )?;

    let payloads = window_payloads(
        envelope.schema_version,
        &envelope.project,
        &envelope.snapshot,
        envelope.phase.as_deref(),
        envelope.models,
    );
    let mut sinks = open_opening_sinks(&state, SnapshotKind::Windows, payloads)?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue; // tolerate a trailing blank line
        }
        let line: crate::contract::StreamWindow =
            serde_json::from_str(&line).map_err(|e| (StatusCode::BAD_REQUEST, format!("bad window line: {e}")))?;
        check_declared(&declared, &line.model_id)?;
        let sink = sink_for(&mut sinks, &line.model_id, |s| s.model_id.as_str())
            .expect("check_declared already refused any model without a sink");
        sink.push(&line.window)?;
    }

    let outcome = finish_openings(sinks, "window")?;
    Ok(window_ingest_response(envelope.snapshot.taken_at.clone(), snapshot_id_generated, outcome))
}

/// `ServiceError` -> `(StatusCode, String)`, the same message-carrying error
/// shape the ingest and settings handlers already use. It replaced a bare
/// `StatusCode` when `ServiceError::Invalid` arrived: a caller-fault status
/// with no body would leave a client unable to tell a malformed filter from a
/// filter that legitimately matched nothing.
fn map_service_error(err: ServiceError) -> (StatusCode, String) {
    match err {
        ServiceError::Internal(e) => {
            tracing::error!("internal service error: {e:#}");
            // The internal detail is logged, never echoed: a storage path or
            // an io error is not the caller's business.
            (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
        }
        // Caller-fault: the message IS the useful part (which predicate, and
        // why), so it goes back verbatim.
        ServiceError::Invalid(msg) => (StatusCode::BAD_REQUEST, msg),
    }
}

/// Lists every project with at least one stored model — see
/// `service::projects::list_projects`. `200 []` when nothing has been pushed
/// yet: an empty list is a perfectly good answer for a picker, unlike
/// `/rooms`'s 204 (which exists for the poller's specific "nothing posted
/// yet" signal).
pub async fn get_projects(State(state): State<Shared>) -> Result<Json<Vec<ProjectSummary>>, (StatusCode, String)> {
    let projects = projects::list_projects(&state).map_err(map_service_error)?;
    Ok(Json(projects))
}

/// Lists every stored snapshot id for one project, grouped per model — see
/// `service::snapshots::list_project_snapshots`.
pub async fn get_project_snapshots(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
) -> Result<Json<ProjectSnapshotsResponse>, (StatusCode, String)> {
    let result = snapshots::list_project_snapshots(&state, &project_id).map_err(map_service_error)?;
    Ok(Json(result))
}

/// The latest snapshot id for one model — the cheap "what snapshot do I
/// attach my follow-up upload to" call. 404 when the model (or its project)
/// has no latest: unlike the listing's soft empty success, this names one
/// specific resource — see `service::snapshots::latest_snapshot`.
pub async fn get_model_latest_snapshot(
    State(state): State<Shared>,
    Path((project_id, model_id)): Path<(String, String)>,
) -> Result<Json<LatestSnapshot>, (StatusCode, String)> {
    let result = snapshots::latest_snapshot(&state, &project_id, &model_id).map_err(map_service_error)?;
    match result {
        None => Err((StatusCode::NOT_FOUND, "no snapshots stored for that project/model".to_string())),
        Some(latest) => Ok(Json(latest)),
    }
}

/// The quarantined push waiting on one model, if any. 404 when there is none —
/// same one-specific-resource convention as `get_model_latest_snapshot`.
///
/// The read half of the re-phase flow: a push whose phase disagrees with its
/// model's is answered `202` and stored inert, and that response is the only
/// other place the quarantine is ever announced. Without this route, nobody who
/// wasn't watching the push could discover there is something to activate.
pub async fn get_model_pending_snapshot(
    State(state): State<Shared>,
    Path((project_id, model_id)): Path<(String, String)>,
) -> Result<Json<PendingSnapshot>, (StatusCode, String)> {
    let result = snapshots::pending_snapshot(&state, &project_id, &model_id).map_err(map_service_error)?;
    match result {
        None => Err((StatusCode::NOT_FOUND, "no pending push for that project/model".to_string())),
        Some(pending) => Ok(Json(pending)),
    }
}

/// Activate the quarantined push: make it live and re-phase the model to its
/// phase. 404 when nothing is pending.
///
/// The only route in the server that can change a model's phase. A `POST` with
/// no body — the resource being acted on is fully identified by the path, and
/// there is exactly one pending push per model, so there is nothing to select.
pub async fn activate_model_pending_snapshot(
    State(state): State<Shared>,
    Path((project_id, model_id)): Path<(String, String)>,
) -> Result<Json<PendingSnapshot>, (StatusCode, String)> {
    let result = snapshots::activate_pending_snapshot(&state, &project_id, &model_id).map_err(map_service_error)?;
    match result {
        None => Err((StatusCode::NOT_FOUND, "no pending push for that project/model".to_string())),
        Some(activated) => Ok(Json(activated)),
    }
}

/// Lists every uploaded snapshot id for one project's named reference source.
/// Soft-empty for unknown projects, same as the model-snapshot listing.
pub async fn get_reference_snapshots(
    State(state): State<Shared>,
    Path((project_id, source)): Path<(String, String)>,
) -> Result<Json<ReferenceSnapshotList>, (StatusCode, String)> {
    let result = reference::list_reference_snapshots(&state, &project_id, &source).map_err(map_service_error)?;
    Ok(Json(result))
}

/// A parsed summary of the latest uploaded CSV for one project's named
/// reference source. 404 when there is none: this names one specific
/// resource, same convention as `get_model_latest_snapshot`.
pub async fn get_reference_latest(
    State(state): State<Shared>,
    Path((project_id, source)): Path<(String, String)>,
) -> Result<Json<ReferenceSnapshotInfo>, (StatusCode, String)> {
    let result = reference::get_reference_snapshot(&state, &project_id, &source, None).map_err(map_service_error)?;
    match result {
        None => Err((StatusCode::NOT_FOUND, format!("no '{source}' upload stored for that project"))),
        Some(info) => Ok(Json(info)),
    }
}

/// Lists one project's milestones for the viewer's picker — see
/// `service::milestones::list_milestones`.
pub async fn get_project_milestones(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
) -> Result<Json<MilestonesResponse>, (StatusCode, String)> {
    let result = milestones::list_milestones(&state, &project_id).map_err(map_service_error)?;
    Ok(Json(result))
}

/// Lists the distinct "Building" classification values for one project — see
/// `service::projects::list_buildings`.
pub async fn get_project_buildings(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
) -> Result<Json<BuildingsResponse>, (StatusCode, String)> {
    let buildings = projects::list_buildings(&state, &project_id).map_err(map_service_error)?;
    Ok(Json(buildings))
}

/// Optional scoping for `GET /rooms`. All absent keeps today's behaviour:
/// merge every stored model globally (backwards compatible). `milestone`
/// names a per-project milestone; models are then served from the snapshots
/// that milestone pins instead of their latest (see
/// `service::rooms::assemble_rooms`).
#[derive(Deserialize)]
pub struct RoomsQuery {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// Comma-separated property predicates, all of which must hold, e.g.
    /// `?filter=Department=Cardiology,Area>20`. A value containing a literal
    /// comma must be quoted (`Department="A, B"`). Exists for programmatic
    /// callers — the viewer holds the whole payload and matches locally, so it
    /// never sends this. See `service::rooms::RoomFilter`.
    #[serde(default)]
    pub filter: Option<String>,
}

/// The viewer fetches here — see `service::rooms::assemble_rooms`. Returns
/// 204 when nothing has ever been posted (the service's `None` case); a scope
/// matching nothing still returns 200 with empty arrays; a malformed `filter`
/// is 400 with the parser's message. `RoomsResult` serializes directly — every
/// field is wire shape, so no hand-built JSON is needed here.
///
/// Returns `Response` rather than `Json<..>` so the 204 stays on the `Ok` arm:
/// the error arm now carries a message (`(StatusCode, String)`, the shape the
/// ingest and settings handlers already use), and threading a body-less 204
/// through it would have meant answering the viewer's poll with an empty-bodied
/// error.
/// Turn a data cursor plus the request's own scope into one `ETag` value.
///
/// **The scope has to be in the tag, not just the data.** `service::scope_cursor`
/// answers "which snapshots would this read serve", which is identical for
/// `?building=A` and `?building=B` — the two responses are not. HTTP validates
/// an entity tag against the URL that produced it, but the viewer compares tags
/// in JavaScript across a scope change, so an unqualified tag would let a
/// building switch look like "nothing changed". Hashing the parsed fields rather
/// than the raw query string also means `?a=1&b=2` and `?b=2&a=1` agree, which
/// a raw-string tag would not.
fn etag_for(cursor: &str, scope: &[Option<&str>]) -> String {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    cursor.hash(&mut hasher);
    scope.hash(&mut hasher);
    // Quoted: a bare token is not a legal entity tag, and a proxy that
    // normalises one would break the comparison below.
    format!("\"{:016x}\"", hasher.finish())
}

/// The storey scope an element read was asked for, or a 400 naming the bad
/// value -- the property filter's convention, since a typo that silently read
/// every storey would look exactly like a slow server.
fn parse_storeys(
    elevations: Option<&str>,
    level_ids: Option<&str>,
) -> Result<Option<crate::service::entity_scope::StoreyScope>, (StatusCode, String)> {
    crate::service::entity_scope::StoreyScope::parse(elevations, level_ids)
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))
}

/// Whether the client already holds this exact entity — an `If-None-Match` hit.
///
/// Only the exact-match case is honoured. `*` and weak comparison exist in the
/// spec, but nothing this server talks to sends them, and a wrong "yes" here
/// serves a stale plan indefinitely; a wrong "no" costs one body.
fn is_fresh(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|hdr| hdr.split(',').any(|candidate| candidate.trim() == etag))
}

/// A 304, carrying the tag so a client that lost track can re-sync from it.
fn not_modified(etag: &str) -> Response {
    ([(header::ETAG, etag)], StatusCode::NOT_MODIFIED).into_response()
}

pub async fn get_rooms(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<RoomsQuery>,
) -> Result<Response, (StatusCode, String)> {
    // Parsed here, in the adapter that holds the raw string, then passed down
    // as a domain type -- `service` never sees the query syntax. The known-
    // source vocabulary comes from the live registry, not a fixed list: a
    // `/rooms` request can span every stored project unscoped, so no single
    // project's config can answer "what's before the dot" (see
    // `SettingsRegistry::known_reference_sources`).
    let known = state.settings().known_reference_sources();
    let filter = query
        .filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());

    let scope = rooms::RoomScope {
        project: query.project.as_deref(),
        building: query.building.as_deref(),
        milestone: query.milestone.as_deref(),
        filter: filter.as_ref(),
    };

    // The cheap half first: if the client's tag still matches, nothing below
    // this line has to run at all. That is the entire point — the assemble is
    // what costs, not the transfer.
    let cursor =
        scope_cursor(&state, scope.project, scope.milestone, &[SnapshotKind::Rooms]).map_err(map_service_error)?;
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.building.as_deref(),
            query.milestone.as_deref(),
            query.filter.as_deref(),
        ],
    );
    if is_fresh(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    let result = rooms::assemble_rooms(&state, &scope).map_err(map_service_error)?;

    match result {
        // No tag on a 204: there is no entity to hold, and tagging "nothing"
        // would let the first real push be answered with a 304.
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(([(header::ETAG, etag)], Json(result)).into_response()),
    }
}

/// Data-quality report for the header's validation panel — see
/// Query parameters for `GET /spaces`.
///
/// Its own type rather than `DoorsQuery`, because the two differ in both
/// directions and a shared struct would advertise parameters that do nothing.
/// There is no `building` -- see `service::spaces` for why a space cannot be
/// scoped by one -- and there is a `model`, because this entity's first question
/// is asked per services model.
#[derive(Debug, Deserialize)]
pub struct SpacesQuery {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    #[serde(default)]
    pub filter: Option<String>,
    /// The storeys the viewer is showing, as two comma-separated lists: their
    /// elevations and their level ids. Omitted, every storey is read. See
    /// `service::entity_scope::StoreyScope`.
    #[serde(default)]
    pub storey_elevations: Option<String>,
    #[serde(default)]
    pub storey_level_ids: Option<String>,
}

/// `service::validation::compute_project_validation`.
#[derive(Debug, Deserialize)]
pub struct DoorsQuery {
    #[serde(default)]
    pub project: Option<String>,
    /// Opaque building key from `/projects/{id}/buildings` — a door's building
    /// is its owning room's, so this became answerable when
    /// `[doors] room_attribution` decided which room owns a door.
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// Comma-separated property predicates, same grammar as `RoomsQuery::filter`
    /// — plus the door intrinsics `$id`, `$type_id`, `$type_name`, `$level_id`,
    /// `$from_room` and `$to_room`.
    #[serde(default)]
    pub filter: Option<String>,
    /// The storeys the viewer is showing, as two comma-separated lists: their
    /// elevations and their level ids. Omitted, every storey is read. See
    /// `service::entity_scope::StoreyScope`.
    #[serde(default)]
    pub storey_elevations: Option<String>,
    #[serde(default)]
    pub storey_level_ids: Option<String>,
}

/// The doors read. Mirrors `get_rooms`, minus `?building=` — a door's building
/// depends on which of its rooms owns it, which is an open design question
/// (`service::openings`' module doc).
pub async fn get_doors(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<DoorsQuery>,
) -> Result<Response, (StatusCode, String)> {
    // The same registry-wide source vocabulary `/rooms` parses against, even
    // though no door carries a joined source yet: parsing a filter differently
    // per entity would fork the grammar, and `drofus.NetArea` on a door resolves
    // to `Absent` (matching nothing) rather than erroring. See
    // `impl FilterTarget for DoorResponse`.
    let known = state.settings().known_reference_sources();
    let filter = query
        .filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());

    let storeys = parse_storeys(query.storey_elevations.as_deref(), query.storey_level_ids.as_deref())?;
    let scope = openings::OpeningScope {
        project: query.project.as_deref(),
        building: query.building.as_deref(),
        milestone: query.milestone.as_deref(),
        filter: filter.as_ref(),
        storeys: storeys.as_ref(),
    };

    // Both kinds, because a doors response is not a function of doors alone:
    // ownership and the geometric resolver read the scope's *rooms*
    // (`openings::build_candidates`), so a rooms push changes this body.
    let cursor = scope_cursor(&state, scope.project, scope.milestone, &[SnapshotKind::Rooms, SnapshotKind::Doors])
        .map_err(map_service_error)?;
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.building.as_deref(),
            query.milestone.as_deref(),
            query.filter.as_deref(),
            query.storey_elevations.as_deref(),
            query.storey_level_ids.as_deref(),
        ],
    );
    if is_fresh(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    let result =
        openings::assemble_openings::<crate::contract::DoorPayload>(&state, openings::OpeningKind::Doors, &scope)
            .map_err(map_service_error)?;

    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(assembled) => {
            Ok(([(header::ETAG, etag)], Json(openings::DoorsResult::from_assembled(assembled))).into_response())
        }
    }
}

/// The FF&E read.
///
/// **Not `get_doors` with two lookups changed** -- which is what `get_windows`
/// is, and the contrast is the point. An item is a different record, so this
/// calls a different assembly; what the two share is everything around the
/// assembly, and none of it is written twice (`service::entity_scope`).
///
/// Takes the same query struct as the openings reads. `?building=` works and
/// means the same thing -- an item's building is its room's building, and a
/// homeless item matches none. `?filter=` parses against the same registry-wide
/// source vocabulary, so a predicate means the same thing on every entity;
/// `$category` and `$room` are the two intrinsics an item adds.
pub async fn get_ffe(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<DoorsQuery>,
) -> Result<Response, (StatusCode, String)> {
    let known = state.settings().known_reference_sources();
    let filter = query
        .filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());

    let storeys = parse_storeys(query.storey_elevations.as_deref(), query.storey_level_ids.as_deref())?;
    let scope = items::ItemScope {
        project: query.project.as_deref(),
        building: query.building.as_deref(),
        milestone: query.milestone.as_deref(),
        filter: filter.as_ref(),
        storeys: storeys.as_ref(),
        with_components: false,
    };

    // Both kinds, because an FF&E response is not a function of FF&E alone:
    // `?building=` and the geometric resolver read the scope's *rooms*, so a
    // rooms push changes this body.
    let cursor = scope_cursor(&state, scope.project, scope.milestone, &[SnapshotKind::Rooms, SnapshotKind::Ffe])
        .map_err(map_service_error)?;
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.building.as_deref(),
            query.milestone.as_deref(),
            query.filter.as_deref(),
            query.storey_elevations.as_deref(),
            query.storey_level_ids.as_deref(),
        ],
    );
    if is_fresh(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    match items::assemble_items(&state, &scope).map_err(map_service_error)? {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(([(header::ETAG, etag)], Json(result)).into_response()),
    }
}

/// `GET /spaces` -- every scoped model's latest spaces.
///
/// **The ETag depends on spaces alone**, unlike `/ffe` and `/doors` whose bodies
/// move when a *rooms* push changes what their room references resolve to. A
/// space names no room, so nothing outside its own snapshot can change this
/// response. When the space-to-room reconciliation lands it will live in QA,
/// where the two sides are compared explicitly rather than folded into a cache
/// key here.
pub async fn get_spaces(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<SpacesQuery>,
) -> Result<Response, (StatusCode, String)> {
    let known = state.settings().known_reference_sources();
    let filter = query
        .filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());

    let storeys = parse_storeys(query.storey_elevations.as_deref(), query.storey_level_ids.as_deref())?;
    let scope = spaces::SpaceScope {
        project: query.project.as_deref(),
        model: query.model.as_deref(),
        milestone: query.milestone.as_deref(),
        filter: filter.as_ref(),
        storeys: storeys.as_ref(),
    };

    let cursor =
        scope_cursor(&state, scope.project, scope.milestone, &[SnapshotKind::Spaces]).map_err(map_service_error)?;
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.model.as_deref(),
            query.milestone.as_deref(),
            query.filter.as_deref(),
            query.storey_elevations.as_deref(),
            query.storey_level_ids.as_deref(),
        ],
    );
    if is_fresh(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    match spaces::assemble_spaces(&state, &scope).map_err(map_service_error)? {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(([(header::ETAG, etag)], Json(result)).into_response()),
    }
}

// ======================= ceilings and floors ingest =======================
//
// **One ingest for both, fed by all four routes.** A ceilings push and a floors
// push differ in the list key their payload is stored under, the schema they
// version, and the count key their response names -- all of which are lookups
// on `SurfaceKind` or a type parameter. Everything else below is shared, so the
// buffered and streamed routes of both entities cannot store different things.
//
// **Quarantine on a disagreeing phase, like spaces -- not refusal, like
// openings.** The openings refusal exists for one reason, stated in
// `preflight_openings`: promoting a doors push would re-phase the lineage while
// the rooms stayed behind, stranding every `from_room`/`to_room` it carries. A
// ceiling or a floor carries no room reference at all -- its rooms are derived
// geometrically at read time -- so there is nothing to strand, and geometry does
// not care what phase the lineage claims.
//
// Note the one place these differ from spaces in that argument, since it is
// the sort of thing that reads as an oversight later. A services model usually
// holds no rooms, so "re-phase it with a rooms push first" is advice a spaces
// push cannot take, and that is part of why refusing would be wrong there.
// Ceilings and floors normally DO live beside their rooms, so the advice is
// takeable here. It still is not a reason to refuse: quarantine already leaves
// the operator both options, and refusing would throw away a correct export to
// enforce an ordering nothing downstream needs.

/// One model's result on a ceilings push.
#[derive(Debug, Serialize)]
pub struct CeilingModelIngestResult {
    pub model_id: String,
    pub ceiling_count: usize,
    /// Set when this model's push was quarantined rather than made live, with
    /// the reason. `None` is the ordinary case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

/// The body of a ceilings push response.
#[derive(Debug, Serialize)]
pub struct CeilingIngestResponse {
    /// False when any model was quarantined, in lockstep with the 202.
    pub accepted: bool,
    pub ceiling_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<CeilingModelIngestResult>,
}

impl From<SurfaceOutcome> for CeilingIngestResponse {
    fn from(o: SurfaceOutcome) -> Self {
        Self {
            accepted: !o.any_quarantined,
            ceiling_count: o.total,
            snapshot_taken_at: o.snapshot_taken_at,
            snapshot_id_generated: o.snapshot_id_generated,
            models: o
                .models
                .into_iter()
                .map(|m| CeilingModelIngestResult {
                    model_id: m.model_id,
                    ceiling_count: m.count,
                    quarantined: m.quarantined,
                })
                .collect(),
        }
    }
}

/// One model's result on a floors push. `CeilingModelIngestResult` with its
/// count key renamed, and nothing else.
#[derive(Debug, Serialize)]
pub struct FloorModelIngestResult {
    pub model_id: String,
    pub floor_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

/// The body of a floors push response.
#[derive(Debug, Serialize)]
pub struct FloorIngestResponse {
    pub accepted: bool,
    pub floor_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<FloorModelIngestResult>,
}

impl From<SurfaceOutcome> for FloorIngestResponse {
    fn from(o: SurfaceOutcome) -> Self {
        Self {
            accepted: !o.any_quarantined,
            floor_count: o.total,
            snapshot_taken_at: o.snapshot_taken_at,
            snapshot_id_generated: o.snapshot_id_generated,
            models: o
                .models
                .into_iter()
                .map(|m| FloorModelIngestResult {
                    model_id: m.model_id,
                    floor_count: m.count,
                    quarantined: m.quarantined,
                })
                .collect(),
        }
    }
}

/// One model's result on a walls push. `FloorModelIngestResult` with its count key renamed, and
/// nothing else.
#[derive(Debug, Serialize)]
pub struct WallModelIngestResult {
    pub model_id: String,
    pub wall_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quarantined: Option<String>,
}

/// The body of a walls push response.
#[derive(Debug, Serialize)]
pub struct WallIngestResponse {
    pub accepted: bool,
    pub wall_count: usize,
    pub snapshot_taken_at: String,
    pub snapshot_id_generated: bool,
    pub models: Vec<WallModelIngestResult>,
}

impl From<SurfaceOutcome> for WallIngestResponse {
    fn from(o: SurfaceOutcome) -> Self {
        Self {
            accepted: !o.any_quarantined,
            wall_count: o.total,
            snapshot_taken_at: o.snapshot_taken_at,
            snapshot_id_generated: o.snapshot_id_generated,
            models: o
                .models
                .into_iter()
                .map(|m| WallModelIngestResult {
                    model_id: m.model_id,
                    wall_count: m.count,
                    quarantined: m.quarantined,
                })
                .collect(),
        }
    }
}

/// What a finished surface push amounts to, before it is named for an entity
/// -- `IngestOutcome`'s role, plus the quarantine these entities have and
/// openings do not.
pub struct SurfaceOutcome {
    total: usize,
    any_quarantined: bool,
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    models: Vec<SurfaceModelOutcome>,
}

struct SurfaceModelOutcome {
    model_id: String,
    count: usize,
    quarantined: Option<String>,
}

impl SurfaceOutcome {
    fn status(&self) -> StatusCode {
        if self.any_quarantined {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        }
    }
}

/// Where one model's surfaces go while a push is being read. A live model
/// streams, a quarantined one buffers -- see `SpaceDest`.
enum SurfaceDest<'a, P> {
    Live(StreamingSnapshot<'a>),
    Quarantined { payload: Box<P>, lineage: String },
}

struct SurfaceSink<'a, P> {
    model_id: String,
    dest: SurfaceDest<'a, P>,
}

impl<P: SurfacePayloadKind> SurfaceSink<'_, P> {
    /// Take one surface. Every route feeds sinks through here, so the buffered
    /// and streamed paths cannot store different things.
    fn push(&mut self, surface: Surface) -> Result<(), (StatusCode, String)> {
        match &mut self.dest {
            SurfaceDest::Live(snapshot) => snapshot.push(&surface).map_err(store_failed),
            SurfaceDest::Quarantined { payload, .. } => {
                payload.surfaces_mut().push(surface);
                Ok(())
            }
        }
    }

    fn count(&self) -> usize {
        match &self.dest {
            SurfaceDest::Live(snapshot) => snapshot.count(),
            SurfaceDest::Quarantined { payload, .. } => payload.surfaces().len(),
        }
    }
}

/// Whether the snapshot id was generated, and one sink per declared model.
type OpenedSurfaceSinks<'a, P> = (bool, Vec<SurfaceSink<'a, P>>);

/// Everything a surface push is checked for before any element is read, and
/// one sink per model opened from the decisions -- live or quarantined.
///
/// Normalises the envelope in place and answers whether the snapshot id was
/// generated. No `reject_empty_rooms` equivalent: a model with rooms and no
/// ceilings or floors is ordinary, and the server cannot tell that from a
/// broken export -- the same position it takes on doors. The producer refuses
/// an empty run instead.
fn begin_surface_ingest<'a, P: SurfacePayloadKind>(
    state: &'a Shared,
    envelope: &mut SurfaceStreamEnvelope,
) -> Result<OpenedSurfaceSinks<'a, P>, (StatusCode, String)> {
    let kind = SurfaceKind::of::<P>();
    let snapshot_id_generated = crate::contract::ensure_taken_at(&mut envelope.snapshot);
    envelope.phase = crate::contract::normalize_phase(envelope.phase.as_deref());
    validate_ingest(
        state,
        envelope.schema_version,
        kind.supported_schema(),
        &envelope.project.id,
        &envelope.snapshot.taken_at,
    )?;
    validate_models(envelope.models.iter().map(|m| m.model.id.as_str()))?;

    // Decide every model's fate before any of them is stored.
    let mut decisions = Vec::with_capacity(envelope.models.len());
    for m in &envelope.models {
        let key = ModelKey { project_id: envelope.project.id.clone(), model_id: m.model.id.clone() };
        decisions.push(decide_phase(state, &key, envelope.phase.as_deref())?);
        // Worth more here than on an entity with an authored reference: the
        // room join is geometric, so a model placed wrongly does not produce a
        // wrong room -- it produces no room at all, on every element it holds,
        // and "homeless" is a legal state these entities report rather than an
        // error anything raises.
        warn_on_transform_drift(m.model_to_shared.as_ref(), &envelope.project.id, &m.model.id);
    }

    let mut sinks = Vec::with_capacity(envelope.models.len());
    for (model, decision) in std::mem::take(&mut envelope.models).into_iter().zip(decisions) {
        let model_id = model.model.id.clone();
        let payload = P::from_model_envelope(
            envelope.schema_version,
            envelope.project.clone(),
            envelope.snapshot.clone(),
            envelope.phase.clone(),
            model,
        );
        let dest = match decision {
            PhaseDecision::Accept => {
                SurfaceDest::Live(state.open_opening_snapshot(kind.snapshot_kind(), &payload).map_err(store_failed)?)
            }
            PhaseDecision::Quarantine { lineage } => SurfaceDest::Quarantined { payload: Box::new(payload), lineage },
        };
        sinks.push(SurfaceSink { model_id, dest });
    }
    Ok((snapshot_id_generated, sinks))
}

/// Commit every sink and report the push.
fn finish_surfaces<P: SurfacePayloadKind>(
    state: &Shared,
    project: &Project,
    snapshot_taken_at: String,
    snapshot_id_generated: bool,
    sinks: Vec<SurfaceSink<'_, P>>,
) -> Result<SurfaceOutcome, (StatusCode, String)> {
    let kind = SurfaceKind::of::<P>();
    let mut models = Vec::with_capacity(sinks.len());
    let mut total = 0usize;
    let mut any_quarantined = false;
    for sink in sinks {
        let count = sink.count();
        total += count;
        let SurfaceSink { model_id, dest } = sink;
        let key = ModelKey { project_id: project.id.clone(), model_id: model_id.clone() };
        let quarantined = match dest {
            SurfaceDest::Live(snapshot) => {
                snapshot.commit().map_err(store_failed)?;
                None
            }
            SurfaceDest::Quarantined { payload, lineage } => {
                let pushed = payload.phase().unwrap_or_default().to_string();
                state
                    .set_pending_snapshot(&key, kind.snapshot_kind(), payload.as_ref())
                    .map_err(store_failed)?;
                tracing::warn!(
                    "quarantined {} push for {}/{}: phase {:?} disagrees with the model's {:?}",
                    kind.snapshot_kind().label(),
                    key.project_id,
                    key.model_id,
                    pushed,
                    lineage
                );
                Some(format!(
                    "stored but not live: this push is phase {pushed:?} while the model is {lineage:?}. \
                     A model's phase is fixed once set; activate this push to re-phase the model."
                ))
            }
        };
        any_quarantined |= quarantined.is_some();
        models.push(SurfaceModelOutcome { model_id, count, quarantined });
    }
    tracing::info!("received {} {}(s) across {} model(s)", total, kind.element_label(), models.len());
    Ok(SurfaceOutcome { total, any_quarantined, snapshot_taken_at, snapshot_id_generated, models })
}

/// A buffered push, already taken apart into the streamed route's shape.
fn ingest_surface_parts<P: SurfacePayloadKind>(
    state: &Shared,
    (mut envelope, elements): SurfaceUploadParts,
) -> Result<SurfaceOutcome, (StatusCode, String)> {
    let (generated, mut sinks) = begin_surface_ingest::<P>(state, &mut envelope)?;
    for (model_id, surfaces) in elements {
        let sink = sink_for(&mut sinks, &model_id, |s| s.model_id.as_str()).expect("every declared model has a sink");
        for surface in surfaces {
            sink.push(surface)?;
        }
    }
    finish_surfaces(state, &envelope.project, envelope.snapshot.taken_at.clone(), generated, sinks)
}

/// A streamed NDJSON push: line 1 is the envelope, every following line one
/// `StreamSurface` tagged with its model.
async fn ingest_surface_stream<P: SurfacePayloadKind>(
    state: &Shared,
    body: Body,
) -> Result<SurfaceOutcome, (StatusCode, String)> {
    let kind = SurfaceKind::of::<P>();
    let stream = body.into_data_stream().map(|r| r.map_err(std::io::Error::other));
    let reader = StreamReader::new(stream);
    let mut lines = reader.lines();

    let first = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
        .ok_or((StatusCode::BAD_REQUEST, "empty body".into()))?;
    let mut envelope: SurfaceStreamEnvelope =
        serde_json::from_str(&first).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("bad envelope: {e}")))?;
    let (generated, mut sinks) = begin_surface_ingest::<P>(state, &mut envelope)?;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("read error: {e}")))?
    {
        if line.trim().is_empty() {
            continue;
        }
        let label = kind.element_label();
        let framed: StreamSurface =
            serde_json::from_str(&line).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("bad {label}: {e}")))?;
        let sink = sink_for(&mut sinks, &framed.model_id, |s| s.model_id.as_str()).ok_or((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{label} names model {:?}, which the envelope did not declare", framed.model_id),
        ))?;
        sink.push(framed.surface)?;
    }

    finish_surfaces(state, &envelope.project, envelope.snapshot.taken_at.clone(), generated, sinks)
}

/// Buffered ceilings ingest (`POST /ceilings`).
pub async fn ingest_ceilings(
    State(state): State<Shared>,
    Json(upload): Json<crate::contract::CeilingsUpload>,
) -> Result<(StatusCode, Json<CeilingIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_parts::<CeilingPayload>(&state, upload.into_parts())?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// Streaming NDJSON ceilings ingest -- `ingest_ceilings` for a push too large to
/// buffer.
pub async fn ingest_ceilings_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<CeilingIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_stream::<CeilingPayload>(&state, body).await?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// Buffered floors ingest (`POST /floors`).
///
/// Every rule is the ceilings one, and on purpose: an empty push is accepted,
/// a disagreeing phase is quarantined, and a floors push may arrive before its
/// rooms. See the section comment above.
pub async fn ingest_floors(
    State(state): State<Shared>,
    Json(upload): Json<crate::contract::FloorsUpload>,
) -> Result<(StatusCode, Json<FloorIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_parts::<FloorPayload>(&state, upload.into_parts())?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// Streaming NDJSON floors ingest.
pub async fn ingest_floors_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<FloorIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_stream::<FloorPayload>(&state, body).await?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// Buffered walls ingest (`POST /walls`). Every rule is the floors one: an empty push is accepted, a
/// disagreeing phase is quarantined, and a walls push may arrive before its rooms (the room ids it
/// names are Revit's, and an unknown one is a reported state, not a refusal).
pub async fn ingest_walls(
    State(state): State<Shared>,
    Json(upload): Json<crate::contract::WallsUpload>,
) -> Result<(StatusCode, Json<WallIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_parts::<WallPayload>(&state, upload.into_parts())?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// Streaming NDJSON walls ingest.
pub async fn ingest_walls_stream(
    State(state): State<Shared>,
    body: Body,
) -> Result<(StatusCode, Json<WallIngestResponse>), (StatusCode, String)> {
    let outcome = ingest_surface_stream::<WallPayload>(&state, body).await?;
    Ok((outcome.status(), Json(outcome.into())))
}

/// What a `/ceilings` or `/floors` read is scoped to.
///
/// No `?filter=` and no `?building=`, and both omissions are deliberate rather
/// than pending. The filter grammar resolves reference-source names, and no
/// reference source declares either entity yet, so parsing one here would
/// advertise a vocabulary with nothing in it. `?building=` scopes an element
/// *through the room that owns it*, which for a surface is a list rather than
/// one room -- a ceiling lying over two rooms in two buildings has no single
/// building, and inventing one is worse than not offering the parameter.
#[derive(Debug, Deserialize)]
pub struct SurfacesQuery {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// The storeys the viewer is showing, as two comma-separated lists: their
    /// elevations and their level ids. Omitted, every storey is read. See
    /// `service::entity_scope::StoreyScope`.
    #[serde(default)]
    pub storey_elevations: Option<String>,
    #[serde(default)]
    pub storey_level_ids: Option<String>,
}

/// The shared read behind `/ceilings` and `/floors`: `R` names the body.
fn get_surfaces<P: SurfacePayloadKind, R: From<surfaces::Assembled> + Serialize>(
    state: &Shared,
    headers: &HeaderMap,
    query: &SurfacesQuery,
) -> Result<Response, (StatusCode, String)> {
    let kind = SurfaceKind::of::<P>();
    let storeys = parse_storeys(query.storey_elevations.as_deref(), query.storey_level_ids.as_deref())?;
    let scope = surfaces::SurfaceScope {
        project: query.project.as_deref(),
        milestone: query.milestone.as_deref(),
        storeys: storeys.as_ref(),
    };

    // The cursor covers ROOMS as well as the entity, which no reference-joined
    // entity read needs to do. Attribution is derived from the rooms in scope,
    // so a rooms push with no surfaces push behind it still changes every
    // answer here -- a cursor over the entity alone would serve a stale 304
    // after the rooms moved underneath it.
    let cursor = scope_cursor(state, scope.project, scope.milestone, &[kind.snapshot_kind(), SnapshotKind::Rooms])
        .map_err(map_service_error)?;
    // The kind needs no slot: the cursor already hashes it.
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.milestone.as_deref(),
            query.storey_elevations.as_deref(),
            query.storey_level_ids.as_deref(),
        ],
    );
    if is_fresh(headers, &etag) {
        return Ok(not_modified(&etag));
    }

    match surfaces::assemble_surfaces::<P>(state, &scope).map_err(map_service_error)? {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(assembled) => Ok(([(header::ETAG, etag)], Json(R::from(assembled))).into_response()),
    }
}

/// The ceilings read. Every row carries the rooms it lies over, derived
/// geometrically on this read and never stored.
pub async fn get_ceilings(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<SurfacesQuery>,
) -> Result<Response, (StatusCode, String)> {
    get_surfaces::<CeilingPayload, surfaces::CeilingsResult>(&state, &headers, &query)
}

/// The floors read -- the ceilings read under its own key, attributed by the
/// same rule. See `service::surface_attribution`.
pub async fn get_floors(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<SurfacesQuery>,
) -> Result<Response, (StatusCode, String)> {
    get_surfaces::<FloorPayload, surfaces::FloorsResult>(&state, &headers, &query)
}

/// The walls read: the surfaces read under its own key, with each wall's rooms taken from Revit's own
/// boundary segments (`Surface::bounds_rooms`) rather than measured.
pub async fn get_walls(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<SurfacesQuery>,
) -> Result<Response, (StatusCode, String)> {
    get_surfaces::<WallPayload, surfaces::WallsResult>(&state, &headers, &query)
}

/// The windows read. The doors read with two lookups changed, which is the
/// whole claim of the generalisation -- see `service::openings::OpeningKind`.
///
/// Mirrors `get_rooms`, minus `?building=` — a door's building
/// depends on which of its rooms owns it, which is an open design question
/// (`service::openings`' module doc).
pub async fn get_windows(
    State(state): State<Shared>,
    headers: HeaderMap,
    Query(query): Query<DoorsQuery>,
) -> Result<Response, (StatusCode, String)> {
    // The same registry-wide source vocabulary `/rooms` parses against, even
    // though no door carries a joined source yet: parsing a filter differently
    // per entity would fork the grammar, and `drofus.NetArea` on a door resolves
    // to `Absent` (matching nothing) rather than erroring. See
    // `impl FilterTarget for DoorResponse`.
    let known = state.settings().known_reference_sources();
    let filter = query
        .filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());

    let storeys = parse_storeys(query.storey_elevations.as_deref(), query.storey_level_ids.as_deref())?;
    let scope = openings::OpeningScope {
        project: query.project.as_deref(),
        building: query.building.as_deref(),
        milestone: query.milestone.as_deref(),
        filter: filter.as_ref(),
        storeys: storeys.as_ref(),
    };

    // Both kinds, because a doors response is not a function of doors alone:
    // ownership and the geometric resolver read the scope's *rooms*
    // (`openings::build_candidates`), so a rooms push changes this body.
    let cursor = scope_cursor(&state, scope.project, scope.milestone, &[SnapshotKind::Rooms, SnapshotKind::Windows])
        .map_err(map_service_error)?;
    let etag = etag_for(
        &cursor,
        &[
            query.project.as_deref(),
            query.building.as_deref(),
            query.milestone.as_deref(),
            query.filter.as_deref(),
            query.storey_elevations.as_deref(),
            query.storey_level_ids.as_deref(),
        ],
    );
    if is_fresh(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    let result =
        openings::assemble_openings::<crate::contract::WindowPayload>(&state, openings::OpeningKind::Windows, &scope)
            .map_err(map_service_error)?;

    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(assembled) => {
            Ok(([(header::ETAG, etag)], Json(openings::WindowsResult::from_assembled(assembled))).into_response())
        }
    }
}

pub async fn get_project_validation(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
) -> Result<Json<ValidationResponse>, (StatusCode, String)> {
    let report = validation::compute_project_validation(&state, &project_id).map_err(map_service_error)?;
    Ok(Json(report))
}

/// Optional building/milestone scoping for `GET /projects/{id}/areas` (the
/// project itself is the path id). Same scoping vocabulary as `/rooms`.
#[derive(Deserialize)]
pub struct AreasQuery {
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
}

/// Hierarchy gross-area footprints for one project — see
/// `service::areas::assemble_areas`. 204 when nothing has ever been posted
/// (mirrors `/rooms`, including keeping that 204 on the `Ok` arm so it stays
/// body-less now that the error arm carries a message); a scope matching
/// nothing is 200 with empty `groups`.
pub async fn get_project_areas(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<AreasQuery>,
) -> Result<Response, (StatusCode, String)> {
    let result = areas::assemble_areas(&state, &project_id, query.building.as_deref(), query.milestone.as_deref())
        .map_err(map_service_error)?;
    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// Scoping for `GET /projects/{id}/adjacency`: the same `?building=` /
/// `?milestone=` vocabulary as `/rooms` and `/areas`, plus the tunable wall
/// tolerance.
///
/// `wall_max` is `Option<String>`, not `Option<f64>`, on purpose. Taken as a
/// float, axum's own `Query` deserialization rejects `?wall_max=abc` *before*
/// this handler runs, with its own wording and no idea that zero is meaningful
/// or that five feet is the ceiling. Parsing it here means every bad tolerance —
/// unparseable, negative, absurd — comes back through one path with one voice,
/// and the range rules stay in `service::adjacency` where both front doors read
/// them.
#[derive(Deserialize)]
pub struct AdjacencyQuery {
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    #[serde(default)]
    pub wall_max: Option<String>,
}

/// Room-to-room adjacency graph for one project — see
/// `service::adjacency::assemble_adjacency`. 204 when nothing has ever been
/// posted (mirrors `/rooms` and `/areas`); a scope matching nothing is 200 with
/// empty `nodes`/`edges`.
///
/// A bad `wall_max` is **400**, not 422: in this codebase 422 is the ingest
/// status (a schema mismatch, a malformed `taken_at`), while a caller-fault read
/// parameter travels as `ServiceError::Invalid` and maps to 400 — exactly how
/// `/rooms` already answers a malformed `?filter=`. Loud over a silent clamp
/// either way; only the number differs.
pub async fn get_project_adjacency(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<AdjacencyQuery>,
) -> Result<Response, (StatusCode, String)> {
    let wall_max = match query.wall_max.as_deref() {
        None | Some("") => None,
        Some(raw) => Some(
            raw.parse::<f64>()
                .map_err(|_| map_service_error(ServiceError::Invalid(format!("wall_max {raw:?} is not a number"))))?,
        ),
    };

    let result = adjacency::assemble_adjacency(
        &state,
        &project_id,
        query.building.as_deref(),
        query.milestone.as_deref(),
        wall_max,
    )
    .map_err(map_service_error)?;

    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// Scoping and route for `GET /projects/{id}/connectivity`. Every value is a
/// string for the reason `AdjacencyQuery::wall_max` is: a malformed one should
/// reach `map_service_error` and be answered in this API's words.
#[derive(Deserialize)]
pub struct ConnectivityQuery {
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// Predicates over DOORS (the `/doors` grammar). A door that fails one is
    /// not in the graph.
    #[serde(default)]
    pub door_filter: Option<String>,
    /// The start room id, and its model when the id alone is ambiguous.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub from_model: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub to_model: Option<String>,
    /// Where in each room the route starts and ends, in the plan's own coordinates
    /// (what a route's `start` and `end` answer in). Both coordinates or neither;
    /// absent means the room's centre.
    #[serde(default)]
    pub from_x: Option<String>,
    #[serde(default)]
    pub from_y: Option<String>,
    #[serde(default)]
    pub to_x: Option<String>,
    #[serde(default)]
    pub to_y: Option<String>,
    /// The width in mm of an object that has to make the trip. A door or open wall
    /// narrower than this is not passable; 0 or absent checks nothing.
    #[serde(default)]
    pub width_mm: Option<String>,
    /// What the frame takes off a door's footprint width to give its clear opening, in
    /// mm. Absent means the project's setting.
    #[serde(default)]
    pub frame_mm: Option<String>,
    /// The height in mm of an object that has to make the trip. A door or a ROOM lower
    /// than this is not passable; 0 or absent checks nothing.
    #[serde(default)]
    pub height_mm: Option<String>,
    /// The room property holding a room's clear height, overriding the project's setting.
    #[serde(default)]
    pub height_property: Option<String>,
    /// `distance` (default) or `hops`.
    #[serde(default)]
    pub metric: Option<String>,
    /// How a route runs inside rooms: `door_to_door` (default) or `centroid`; see
    /// `service::routing`, and `methods` in the answer for what each is.
    #[serde(default)]
    pub method: Option<String>,
    /// `summary` (default: components, isolated rooms, counts and the route) or
    /// `full` (also every node and edge).
    #[serde(default)]
    pub detail: Option<String>,
}

/// Door connectivity and, when `from` and `to` are given, the shortest route
/// between two rooms — see `service::connectivity`. 204 when no rooms have ever
/// been pushed; an unreachable pair is a 200 with `path.found = false`.
pub async fn get_project_connectivity(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<ConnectivityQuery>,
) -> Result<Response, (StatusCode, String)> {
    let known = state.settings().known_reference_sources();
    let door_filter = query
        .door_filter
        .as_deref()
        .map(|s| rooms::RoomFilter::parse_query(s, &known))
        .transpose()
        .map_err(|msg| map_service_error(ServiceError::Invalid(msg)))?
        .filter(|f| !f.is_empty());
    let metric = connectivity::Metric::parse(query.metric.as_deref()).map_err(map_service_error)?;
    let detail = connectivity::Detail::parse(query.detail.as_deref()).map_err(map_service_error)?;
    let method = routing::Method::parse(query.method.as_deref()).map_err(map_service_error)?;
    let number = |raw: Option<&str>, name: &str| -> Result<Option<f64>, (StatusCode, String)> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None => Ok(None),
            Some(s) => s
                .parse::<f64>()
                .map(Some)
                .map_err(|_| map_service_error(ServiceError::Invalid(format!("{name} {s:?} is not a number")))),
        }
    };
    let from_at = connectivity::point(
        number(query.from_x.as_deref(), "from_x")?,
        number(query.from_y.as_deref(), "from_y")?,
        "start",
    )
    .map_err(map_service_error)?;
    let to_at =
        connectivity::point(number(query.to_x.as_deref(), "to_x")?, number(query.to_y.as_deref(), "to_y")?, "end")
            .map_err(map_service_error)?;
    let route = connectivity::endpoints_at(
        query.from.as_deref(),
        query.from_model.as_deref(),
        from_at,
        query.to.as_deref(),
        query.to_model.as_deref(),
        to_at,
    )
    .map_err(map_service_error)?;
    let (clear_width_mm, frame_allowance_mm) = connectivity::width_params(
        number(query.width_mm.as_deref(), "width_mm")?,
        number(query.frame_mm.as_deref(), "frame_mm")?,
    )
    .map_err(map_service_error)?;
    let scope = connectivity::ConnectivityScope {
        building: query.building.as_deref(),
        milestone: query.milestone.as_deref(),
        door_filter: door_filter.as_ref(),
        clear_width_mm,
        frame_allowance_mm,
        clear_height_mm: connectivity::height_param(number(query.height_mm.as_deref(), "height_mm")?)
            .map_err(map_service_error)?,
        height_property: query.height_property.as_deref().filter(|p| !p.trim().is_empty()),
        ignore_cuts: false,
    };

    let result = connectivity::assemble_connectivity(
        &state,
        &project_id,
        &scope,
        route.as_ref().map(|(a, b)| (a, b)),
        metric,
        method,
        detail,
    )
    .map_err(map_service_error)?;
    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// One start point of a reach: a room, and where in it.
#[derive(Deserialize)]
pub struct ReachSourceBody {
    pub room_id: String,
    /// Only needed when `room_id` exists in more than one model.
    #[serde(default)]
    pub model_id: Option<String>,
    /// Where in the room, in the plan's coordinates: both or neither.
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
}

/// What to measure: a walk of `limit_mm` from these sources, on a grid. A POST body for
/// the reason `ComparisonRequest` is one: the sources are a list.
#[derive(Deserialize)]
pub struct ReachBody {
    pub sources: Vec<ReachSourceBody>,
    pub limit_mm: Option<f64>,
    /// Grid spacing in mm; 1000 when absent.
    #[serde(default)]
    pub spacing_mm: Option<f64>,
    /// Treat the closed walls inside open zones as open.
    #[serde(default)]
    pub ignore_cuts: bool,
    /// `exact` (default) or `grid`: how each cell's walk is measured.
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
}

/// How far a walk reaches from some start points, as a grid over the plan -- see
/// `service::reach`. 204 when no rooms have ever been pushed; a room nothing reaches is
/// a 200 that says so.
pub async fn post_project_reach(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Json(body): Json<ReachBody>,
) -> Result<Response, (StatusCode, String)> {
    let sources = body
        .sources
        .iter()
        .map(|s| reach::source(&s.room_id, s.model_id.as_deref(), s.x, s.y))
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_service_error)?;
    let (limit_mm, spacing_mm) = reach::params(body.limit_mm, body.spacing_mm).map_err(map_service_error)?;
    let method = reach::Method::parse(body.method.as_deref()).map_err(map_service_error)?;
    let scope = reach::ReachScope {
        method,
        building: body.building.as_deref(),
        milestone: body.milestone.as_deref(),
        ignore_cuts: body.ignore_cuts,
    };
    let result = reach::assemble_reach(&state, &project_id, &scope, &sources, limit_mm, spacing_mm)
        .map_err(map_service_error)?;
    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// Where the eye is and how far it sees: a POST body, like reach, because the eye is a room and a point.
#[derive(Deserialize)]
pub struct FieldOfViewBody {
    pub room_id: String,
    /// Only needed when `room_id` exists in more than one model.
    #[serde(default)]
    pub model_id: Option<String>,
    /// Where in the room, in the plan frame (feet); both or neither (neither is the room's centre).
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    /// Above the room's floor, in mm; 1700 when absent.
    #[serde(default)]
    pub eye_height_mm: Option<f64>,
    /// How far to look, in mm; 30000 when absent.
    #[serde(default)]
    pub range_mm: Option<f64>,
    /// The fan's size; 720 when absent.
    #[serde(default)]
    pub rays: Option<usize>,
    /// Whether doors let the view through; true when absent.
    #[serde(default)]
    pub doors_open: Option<bool>,
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
}

/// What an eye at a point can see at a height, and what the walls hide -- see `service::field_of_view`. 204 when no
/// rooms have ever been pushed.
pub async fn post_project_field_of_view(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Json(body): Json<FieldOfViewBody>,
) -> Result<Response, (StatusCode, String)> {
    let eye = field_of_view::eye(&body.room_id, body.model_id.as_deref(), body.x, body.y).map_err(map_service_error)?;
    let look = field_of_view::params(body.eye_height_mm, body.range_mm, body.rays, body.doors_open)
        .map_err(map_service_error)?;
    let scope = field_of_view::FovScope { building: body.building.as_deref(), milestone: body.milestone.as_deref() };
    let result =
        field_of_view::assemble_field_of_view(&state, &project_id, &scope, &eye, &look).map_err(map_service_error)?;
    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// The room whose stack to read, for `GET /projects/{id}/stack`.
#[derive(Deserialize)]
pub struct StackQuery {
    pub room: String,
    /// Only needed when `room` exists in more than one model.
    #[serde(default)]
    pub room_model: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
}

/// The rooms over and under one room, ranked, as candidates for a vertical link
/// -- see `service::stacking`. 204 when no rooms have ever been pushed.
pub async fn get_project_stack(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<StackQuery>,
) -> Result<Response, (StatusCode, String)> {
    let result = stacking::stack_candidates(
        &state,
        &project_id,
        &query.room,
        query.room_model.as_deref(),
        query.milestone.as_deref(),
    )
    .map_err(map_service_error)?;
    match result {
        None => Ok(StatusCode::NO_CONTENT.into_response()),
        Some(result) => Ok(Json(result).into_response()),
    }
}

/// The baseline milestone plus the milestones to compare against it. A POST
/// body rather than query params because the compared set is a list (repeated
/// query keys don't deserialize cleanly, and milestone names can contain any
/// character). A POST that reads rather than writes — unusual, and the reason
/// it still sits behind the CORS/Host guards like any other mutating route.
#[derive(Deserialize)]
pub struct ComparisonRequest {
    pub baseline: String,
    #[serde(default)]
    pub others: Vec<String>,
}

/// Milestone comparison for one project — see
/// `service::comparison::compare_milestones`. A read, but POST-shaped for its
/// list input. A project with no `comparison_key` configured returns 200 with
/// `comparison_key_configured: false` (a real state the client renders), not an
/// error.
pub async fn compare_project_milestones(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Json(req): Json<ComparisonRequest>,
) -> Result<Json<ComparisonResponse>, (StatusCode, String)> {
    let result =
        comparison::compare_milestones(&state, &project_id, &req.baseline, &req.others).map_err(map_service_error)?;
    Ok(Json(result))
}

/// What to report, over the wire. A POST body rather than query params for the
/// reason `ComparisonRequest` is one: the column lists are lists, and a Revit
/// property name may contain any character at all.
#[derive(Deserialize)]
pub struct ReportRequest {
    /// `rooms` | `doors` | `windows` | `ceilings` | `floors` | `spaces` | `ffe`.
    pub entity: String,
    /// Report the entity by room rather than as a flat schedule.
    #[serde(default)]
    pub by_room: bool,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub room_columns: Vec<String>,
    #[serde(default)]
    pub measures: Vec<String>,
    /// `per_match` (default) or `per_room`.
    #[serde(default)]
    pub shape: Option<String>,
    #[serde(default)]
    pub include_rooms_without: bool,
    /// Defaults to **true**: an element no room matched is part of the answer,
    /// and a report that dropped it silently would not add up.
    #[serde(default = "default_true")]
    pub include_unattributed: bool,
    #[serde(default)]
    pub building: Option<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    /// Cap the rows returned. `total_rows` still counts them all, so a caller
    /// can say "first 500 of 39,412" and mean it.
    #[serde(default)]
    pub limit: Option<usize>,
    /// The filter tree — see `service::reports::FilterWire`. Absent is every
    /// row, which is also what an empty group means.
    #[serde(default)]
    pub filter: Option<reports::FilterWire>,
}

fn default_true() -> bool {
    true
}

/// `?format=csv` renders the same rows as text/csv.
#[derive(Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    pub format: Option<String>,
}

/// Build one report — `POST /projects/{id}/reports`.
///
/// **A POST that reads**, exactly as `/comparison` is, and for the same reason:
/// the definition does not fit a query string. It sits behind the same
/// CORS/Host guards every mutating route does, which costs nothing and keeps
/// one rule.
///
/// `format=csv` renders here rather than in the page, so a download and an MCP
/// host get the same bytes from the same code. 204 when the entity has never
/// been pushed — "no windows have ever been exported" is a different answer
/// from "no windows matched", and a table cannot tell them apart on its own.
pub async fn build_project_report(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<ReportQuery>,
    Json(req): Json<ReportRequest>,
) -> Result<Response, (StatusCode, String)> {
    let Some(entity) = reports::Entity::parse(&req.entity) else {
        return Err((StatusCode::BAD_REQUEST, format!("unknown entity {:?} for a report", req.entity)));
    };
    let shape = match req.shape.as_deref() {
        None | Some("per_match") => reports::Shape::PerMatch,
        Some("per_room") => reports::Shape::PerRoom,
        Some(other) => {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("unknown shape {other:?} — expected per_match or per_room"),
            ))
        }
    };

    let filter = match &req.filter {
        None => None,
        Some(wire) => {
            let known = state.settings().known_reference_sources();
            Some(wire.parse(&known).map_err(|msg| (StatusCode::BAD_REQUEST, msg))?)
        }
    };
    let definition = reports::ReportDefinition {
        entity,
        by_room: req.by_room,
        columns: req.columns,
        room_columns: req.room_columns,
        measures: req.measures,
        shape,
        include_rooms_without: req.include_rooms_without,
        include_unattributed: req.include_unattributed,
        limit: req.limit,
        offset: None,
        filter,
    };
    let scope = reports::ReportScope {
        project: Some(&project_id),
        building: req.building.as_deref(),
        milestone: req.milestone.as_deref(),
    };

    let Some(result) = reports::build_report(&state, &scope, &definition).map_err(map_service_error)? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };

    if query.format.as_deref() == Some("csv") {
        let csv = reports::to_csv(&result);
        return Ok((
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{}-{}.csv\"", req.entity, project_id),
                ),
            ],
            csv,
        )
            .into_response());
    }
    Ok(Json(result).into_response())
}

/// `?entity=` for the column catalog.
#[derive(Deserialize)]
pub struct ColumnsQuery {
    pub entity: String,
}

/// Which sheets and blueprints each room has and how each arrived — `GET /projects/{id}/room-documents`.
pub async fn get_room_documents(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<room_documents::RoomDocumentsRow>>, (StatusCode, String)> {
    let dir = crate::http_error::projects_dir(&state)?;
    room_documents::rows(&dir, &project_id).map(Json).map_err(map_service_error)
}

/// What a report over one entity may name — `GET /projects/{id}/reports/columns`.
///
/// **A read that exists so a picker stops guessing.** The page used to offer a
/// hand-written list of intrinsics and match property names against a regex to
/// decide whether a filter should compare them as numbers. This answers both
/// from the stored dictionaries, which carry the export's own storage type, and
/// from the project's reference sources.
pub async fn get_report_columns(
    State(state): State<Shared>,
    Path(project_id): Path<String>,
    Query(query): Query<ColumnsQuery>,
) -> Result<Json<reports::ColumnCatalog>, (StatusCode, String)> {
    let Some(entity) = reports::Entity::parse(&query.entity) else {
        return Err((StatusCode::BAD_REQUEST, format!("unknown entity {:?} for a report", query.entity)));
    };
    Ok(Json(reports::column_catalog(&state, Some(&project_id), entity)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Level, Model, Project, Snapshot};
    use crate::reference::ReferenceData;
    use crate::state::{AppState, ProjectReferenceSource, ProjectSettings};
    use crate::storage::MemStore;
    use std::collections::BTreeMap;

    fn make_room(id: &str, name: &str) -> Room {
        Room {
            enclosure: None,
            id: id.to_string(),
            name: name.to_string(),
            level_id: "1".to_string(),
            loops: vec![],
            properties: BTreeMap::new(),
        }
    }

    /// One model's rooms as a v7 upload — the shape every rooms ingest test
    /// builds, since a push is now a bucket even when it carries one model.
    fn rooms_upload(model: &str, ts: &str, phase: Option<&str>, rooms: Vec<Room>) -> RoomsUpload {
        rooms_upload_for("p1", model, ts, phase, rooms)
    }

    /// `rooms_upload` with the project named, for the unregistered-project case.
    fn rooms_upload_for(project: &str, model: &str, ts: &str, phase: Option<&str>, rooms: Vec<Room>) -> RoomsUpload {
        RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: project.to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![room_model(model, rooms)],
        }
    }

    /// One model block, with the two optional per-model facts left unset —
    /// tests that care about them set them on the returned value.
    fn room_model(model: &str, rooms: Vec<Room>) -> crate::contract::RoomModelUpload {
        crate::contract::RoomModelUpload {
            envelope: RoomModelEnvelope {
                model: Model { id: model.to_string(), name: "M".to_string(), source: "revit".to_string() },
                model_to_shared: None,
                room_boundary: None,
                levels: vec![],
            },
            rooms,
        }
    }

    fn make_drofus() -> ReferenceData {
        ReferenceData {
            link_property: "Number".to_string(),
            by_id: BTreeMap::new(),
            reconciliation: BTreeMap::new(),
            all_labels: vec![],
            duplicate_ids: vec![],
            blank_id_rows: 0,
        }
    }

    fn make_bundle() -> ProjectSettings {
        ProjectSettings {
            spaces: Default::default(),
            reference: BTreeMap::from([(
                "drofus".to_string(),
                ProjectReferenceSource {
                    entity: crate::settings::ReferenceEntity::Rooms,
                    data: Some(make_drofus()),
                    fields: vec![],
                },
            )]),
            hierarchy: vec![],
            builtin_properties: vec![],
            room_label: vec!["$name".to_string(), "$id".to_string()],
            milestones: vec![],
            anchor_model: None,
            tag_type_code: None,
            comparison_key: None,
            comparison_properties: vec![],
            areas: Default::default(),
            doors: Default::default(),
            windows: Default::default(),
            ffe: Default::default(),
            hierarchy_exclusions: vec![],
            routing: Default::default(),
            blueprint_audit: Default::default(),
            blueprint_parameters: Default::default(),
            sheet_layout: Default::default(),
        }
    }

    /// Registers one project's bundle under its id -- the shape
    /// `AppState::new` now takes in place of the old five flat fields.
    fn single_project(project_id: &str) -> std::collections::HashMap<String, ProjectSettings> {
        std::collections::HashMap::from([(project_id.to_string(), make_bundle())])
    }

    /// A `RoomsQuery` with no scoping at all -- the viewer's request shape.
    fn unscoped_query() -> RoomsQuery {
        RoomsQuery { project: None, building: None, milestone: None, filter: None }
    }

    /// An empty store yields 204 through the full handler, not just at the
    /// service layer -- the one behavior that genuinely lives at the HTTP
    /// seam (`service::rooms::assemble_rooms` has no notion of "204"). Also
    /// guards that the 204 stayed on the `Ok` arm when the error type grew a
    /// message: the viewer polls on this status and must not receive a body.
    #[tokio::test]
    async fn test_get_rooms_returns_204_when_store_empty() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let response = get_rooms(State(state), HeaderMap::new(), Query(unscoped_query()))
            .await
            .expect("204 is not an error");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    /// One model's surfaces as a model block, with one level at elevation 0.
    fn surface_model(model: &str) -> crate::contract::SurfaceModelEnvelope {
        crate::contract::SurfaceModelEnvelope {
            model: Model { id: model.to_string(), name: "M".to_string(), source: "revit".to_string() },
            model_to_shared: None,
            levels: vec![crate::contract::Level { id: "L1".to_string(), name: "Level 1".to_string(), elevation: 0.0 }],
        }
    }

    /// One model's ceilings as a v1 upload.
    fn ceilings_upload(
        model: &str,
        ts: &str,
        phase: Option<&str>,
        ceilings: Vec<crate::contract::Surface>,
    ) -> crate::contract::CeilingsUpload {
        crate::contract::CeilingsUpload {
            schema_version: crate::contract::SUPPORTED_CEILING_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![crate::contract::CeilingModelUpload { envelope: surface_model(model), ceilings }],
        }
    }

    /// One model's floors as a v1 upload.
    fn floors_upload(
        model: &str,
        ts: &str,
        phase: Option<&str>,
        floors: Vec<crate::contract::Surface>,
    ) -> crate::contract::FloorsUpload {
        crate::contract::FloorsUpload {
            schema_version: crate::contract::SUPPORTED_FLOOR_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![crate::contract::FloorModelUpload { envelope: surface_model(model), floors }],
        }
    }

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> crate::contract::Loop {
        crate::contract::Loop {
            points: vec![
                crate::contract::Point2D { x: x0, y: y0 },
                crate::contract::Point2D { x: x1, y: y0 },
                crate::contract::Point2D { x: x1, y: y1 },
                crate::contract::Point2D { x: x0, y: y1 },
            ],
        }
    }

    fn a_surface_over(id: &str, outer: crate::contract::Loop) -> crate::contract::Surface {
        crate::contract::Surface {
            id: id.to_string(),
            level_id: "L1".to_string(),
            height_offset: Some(8.0),
            polygons: vec![crate::contract::SurfacePolygon { loops: vec![outer] }],
            properties: Default::default(),
            type_properties: Default::default(),
            type_id: None,
            type_name: None,
            bounds_rooms: vec![],
            z_base: None,
            z_top_min: None,
            z_top_max: None,
        }
    }

    fn a_ceiling(id: &str) -> crate::contract::Surface {
        a_surface_over(id, square(0.0, 0.0, 10.0, 10.0))
    }

    /// **An empty ceilings push is accepted, where an empty rooms push is a
    /// 422** -- and the argument is the DOORS one, not the spaces one. A model
    /// with rooms and no ceilings is ordinary (a shell, a base-build package, an
    /// external works file) and the server cannot tell that from a broken
    /// export, so it accepts and the producer refuses instead.
    #[tokio::test]
    async fn test_an_empty_ceilings_push_is_accepted() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, body) =
            ingest_ceilings(State(state), Json(ceilings_upload("m1", "2026-09-10T00:00:00Z", Some("New"), vec![])))
                .await
                .expect("the server cannot tell a shell from a broken export, so it accepts");

        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert_eq!(body.ceiling_count, 0);
        assert_eq!(body.models.len(), 1, "the model is still recorded as having been pushed");
    }

    /// **A disagreeing phase is QUARANTINED (202), not refused** -- the spaces
    /// rule, deliberately not the openings one.
    ///
    /// The openings refusal exists because promoting a doors push would re-phase
    /// the lineage while the rooms stayed behind, stranding every
    /// `from_room`/`to_room` it carries. A ceiling carries no room reference at
    /// all -- its rooms are derived geometrically on every read -- so there is
    /// nothing for a promotion to strand.
    #[tokio::test]
    async fn test_a_disagreeing_ceilings_push_is_quarantined() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (first, _) = ingest_ceilings(
            State(state.clone()),
            Json(ceilings_upload(
                "m1",
                "2026-09-10T00:00:00Z",
                Some("New Construction"),
                vec![a_ceiling("c1")],
            )),
        )
        .await
        .expect("the first push phases the lineage");
        assert_eq!(first, StatusCode::OK);

        let (status, body) = ingest_ceilings(
            State(state),
            Json(ceilings_upload("m1", "2026-09-10T01:00:00Z", Some("Existing"), vec![a_ceiling("c2")])),
        )
        .await
        .expect("a disagreeing phase is stored, not refused");

        assert_eq!(status, StatusCode::ACCEPTED, "202, not 422");
        assert!(!body.accepted);
        let reason = body.models[0].quarantined.as_deref().expect("the reason rides the response");
        assert!(reason.contains("Existing"), "names the pushed phase: {reason}");
        assert!(reason.contains("New Construction"), "and the lineage's: {reason}");
    }

    /// An unphased lineage is phased by whichever push reaches it first, and for
    /// this entity that can legitimately be the ceilings push -- ceilings may
    /// arrive before their rooms, exactly as doors may.
    #[tokio::test]
    async fn test_a_ceilings_push_phases_an_unphased_model() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, body) = ingest_ceilings(
            State(state),
            Json(ceilings_upload(
                "m1",
                "2026-09-10T00:00:00Z",
                Some("New Construction"),
                vec![a_ceiling("c1")],
            )),
        )
        .await
        .expect("nothing has phased this model yet");

        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert!(body.models[0].quarantined.is_none(), "no lineage to disagree with");
    }

    /// A floors push runs the ceilings ingest, so it inherits the ceilings
    /// rules -- and these two are the ones worth pinning, because each is a
    /// deliberate departure from a sibling entity. Zero floors is accepted (the
    /// doors argument: a fit-out model whose slabs live in the base build is
    /// ordinary), and a disagreeing phase is quarantined rather than refused (a
    /// floor carries no room reference for a promotion to strand).
    #[tokio::test]
    async fn test_floors_push_accepts_empty_and_quarantines_a_phase_change() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, body) = ingest_floors(
            State(state.clone()),
            Json(floors_upload("m1", "2026-09-13T00:00:00Z", Some("New"), vec![])),
        )
        .await
        .expect("an empty floors push is accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.floor_count, 0);

        let (status, body) = ingest_floors(
            State(state),
            Json(floors_upload("m1", "2026-09-13T01:00:00Z", Some("Existing"), vec![a_ceiling("f1")])),
        )
        .await
        .expect("a disagreeing phase is stored, not refused");
        assert_eq!(status, StatusCode::ACCEPTED);
        assert!(!body.accepted);
        assert!(body.models[0].quarantined.is_some());
    }

    /// The buffered and streamed floors routes must store identical results --
    /// and store them under `floors`, not `ceilings`. The two entities share
    /// every line of ingest, so the one way they could cross is the kind a
    /// sink is opened with, and this is the test that would see it.
    #[tokio::test]
    async fn test_floors_stream_matches_the_buffered_path() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-09-13T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit","levels":[{"id":"L1","name":"Level 1","elevation":0.0}]}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"f1","level_id":"L1","height_offset":0.0,"#,
            r#""polygons":[{"loops":[{"points":[{"x":0,"y":0},{"x":10,"y":0},{"x":10,"y":10}]}]}]}"#,
            "\n",
            "\n", // a trailing blank line is tolerated, as on the other streams
        );
        let (status, streamed) = ingest_floors_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(streamed.floor_count, 1);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored: crate::contract::FloorPayload = state
            .get_opening_snapshot(SnapshotKind::Floors, &key, "2026-09-13T00:00:00Z")
            .unwrap()
            .expect("stored as floors");
        assert_eq!(stored.floors[0].id, "f1");
        assert_eq!(stored.floors[0].polygons[0].loops[0].points.len(), 3);
        assert!(
            state
                .get_opening_snapshot::<crate::contract::CeilingPayload>(
                    SnapshotKind::Ceilings,
                    &key,
                    "2026-09-13T00:00:00Z"
                )
                .unwrap()
                .is_none(),
            "and nothing landed in the ceilings slot"
        );

        let buffered_state: Shared =
            std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let mut floor = a_surface_over("f1", square(0.0, 0.0, 10.0, 10.0));
        floor.polygons[0].loops[0].points.pop();
        floor.height_offset = Some(0.0);
        let (_, buffered) = ingest_floors(
            State(buffered_state),
            Json(floors_upload("m1", "2026-09-13T00:00:00Z", Some("New Construction"), vec![floor])),
        )
        .await
        .expect("accepted");
        assert_eq!(buffered.floor_count, streamed.floor_count);
    }

    /// **Each route answers under its own key, with one attribution rule.** A
    /// 30,000 sqft slab with an 80 sqft store room on it, pushed as a floor and
    /// as a ceiling: both reads attribute the room. Ceilings once used a
    /// fraction-of-the-ceiling line that dropped a room this small, and floors
    /// a rule of their own; both are gone, so the two answers must agree.
    #[tokio::test]
    async fn test_the_floors_and_ceilings_reads_use_their_own_key_and_one_rule() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let mut store = make_room("store", "Store");
        store.level_id = "L1".to_string();
        store.loops = vec![square(50.0, 50.0, 58.0, 60.0)];
        state
            .set_snapshot(RoomPayload {
                schema_version: SUPPORTED_SCHEMA,
                project: Project { id: "p1".to_string(), name: "P".to_string() },
                model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
                snapshot: Snapshot { taken_at: "2026-09-01T00:00:00Z".to_string() },
                phase: Some("New Construction".to_string()),
                model_to_shared: None,
                room_boundary: None,
                levels: vec![crate::contract::Level {
                    id: "L1".to_string(),
                    name: "Level 1".to_string(),
                    elevation: 0.0,
                }],
                rooms: vec![store],
            })
            .unwrap();
        let slab = a_surface_over("slab", square(0.0, 0.0, 200.0, 150.0));
        let phase = Some("New Construction");
        let _ = ingest_floors(
            State(state.clone()),
            Json(floors_upload("m1", "2026-09-13T00:00:00Z", phase, vec![slab.clone()])),
        )
        .await
        .expect("floors accepted");
        let _ = ingest_ceilings(
            State(state.clone()),
            Json(ceilings_upload("m1", "2026-09-13T00:00:00Z", phase, vec![slab])),
        )
        .await
        .expect("ceilings accepted");

        let read = |response: Response| async move {
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("body");
            serde_json::from_slice::<serde_json::Value>(&bytes).expect("json")
        };
        let query = || {
            Query(SurfacesQuery {
                project: Some("p1".to_string()),
                milestone: None,
                storey_elevations: None,
                storey_level_ids: None,
            })
        };

        let floors = read(get_floors(State(state.clone()), HeaderMap::new(), query()).await.expect("read")).await;
        assert!(
            floors.get("floors").is_some() && floors.get("ceilings").is_none(),
            "floors answer under `floors`"
        );
        let rooms = floors["floors"][0]["rooms"].as_array().expect("rooms list");
        assert_eq!(rooms.len(), 1, "a small room on a large slab is on it");
        assert_eq!(rooms[0]["room_id"], "store");
        assert!(rooms[0].get("fraction_of_element").is_some() && rooms[0].get("mean_width").is_some());

        let ceilings = read(get_ceilings(State(state), HeaderMap::new(), query()).await.expect("read")).await;
        assert!(ceilings.get("ceilings").is_some() && ceilings.get("floors").is_none());
        let ceiling_rooms = ceilings["ceilings"][0]["rooms"].as_array().expect("rooms list");
        assert_eq!(ceiling_rooms.len(), 1, "and the same geometry as a ceiling agrees");
        assert_eq!(ceiling_rooms[0]["room_id"], "store");
    }

    /// A wall's rooms are the ones Revit named (`bounds_rooms`), read back under `walls`, with no
    /// geometry in it: this wall lies BESIDE its room, which the overlap rule (used by floors) would
    /// call "bounds nothing".
    #[tokio::test]
    async fn test_a_wall_reads_back_the_rooms_revit_named_not_a_measured_overlap() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let mut wall = a_surface_over("w1", square(10.0, 0.0, 20.0, 0.5));
        wall.bounds_rooms = vec!["room-a".to_string(), "room-b".to_string()];
        let upload = crate::contract::WallsUpload {
            schema_version: crate::contract::SUPPORTED_WALL_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-12-28T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            models: vec![crate::contract::WallModelUpload {
                envelope: surface_model("m1"),
                walls: vec![wall, a_surface_over("w2", square(30.0, 0.0, 40.0, 0.5))],
            }],
        };
        let (status, body) = ingest_walls(State(state.clone()), Json(upload)).await.expect("walls accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.0.wall_count, 2);

        let response = get_walls(
            State(state),
            HeaderMap::new(),
            Query(SurfacesQuery {
                project: Some("p1".to_string()),
                milestone: None,
                storey_elevations: None,
                storey_level_ids: None,
            }),
        )
        .await
        .expect("read");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("body");
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert!(json.get("walls").is_some() && json.get("floors").is_none(), "answers under `walls`");
        let walls = json["walls"].as_array().unwrap();
        let rooms = walls.iter().find(|w| w["id"] == "w1").unwrap()["rooms"].as_array().unwrap().clone();
        let ids: Vec<&str> = rooms.iter().map(|r| r["room_id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["room-a", "room-b"], "Revit's list, in Revit's order");
        assert_eq!(rooms[0]["model_id"], "m1");
        assert!(walls.iter().find(|w| w["id"] == "w2").unwrap()["rooms"].as_array().unwrap().is_empty());
    }

    fn spaces_upload(model: &str, ts: &str, phase: Option<&str>, spaces: Vec<Room>) -> crate::contract::SpacesUpload {
        crate::contract::SpacesUpload {
            schema_version: crate::contract::SUPPORTED_SPACE_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![crate::contract::SpaceModelUpload {
                envelope: crate::contract::SpaceModelEnvelope {
                    model: Model { id: model.to_string(), name: "M".to_string(), source: "revit".to_string() },
                    model_to_shared: None,
                    room_boundary: None,
                    levels: vec![],
                },
                spaces,
            }],
        }
    }

    /// **An empty spaces push is accepted, where an empty rooms push is a 422.**
    /// The single most entity-specific rule here: "this services model was
    /// audited and holds no spaces" is the finding requirement 1 buys, and a
    /// different fact from "this model was never pushed". A real project has such a model
    /// (an audio-visual one with no spaces), so this is an observed case rather
    /// than a hypothetical one.
    #[tokio::test]
    async fn test_an_empty_spaces_push_is_accepted() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, body) = ingest_spaces(
            State(state),
            Json(spaces_upload("av", "2026-09-06T00:00:00Z", Some("New Construction"), vec![])),
        )
        .await
        .expect("an empty spaces push is a finding, not a fault");

        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert_eq!(body.space_count, 0);
        assert_eq!(body.models.len(), 1, "the model is still recorded as having been audited");
    }

    /// **A disagreeing phase is quarantined (202), not refused** -- the rooms
    /// rule, deliberately not the openings one. The openings refusal exists
    /// because promoting would strand room references, and a space has none.
    ///
    /// The push must also be *retrievable* afterwards, which is what the kind on
    /// the pending slot buys: before it, this payload would have landed in the
    /// rooms quarantine and been parsed as a `RoomPayload` on the way out.
    #[tokio::test]
    async fn test_a_disagreeing_spaces_push_is_quarantined_and_readable() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, _) = ingest_spaces(
            State(state.clone()),
            Json(spaces_upload(
                "me",
                "2026-09-06T00:00:00Z",
                Some("New Construction"),
                vec![make_room("s1", "S")],
            )),
        )
        .await
        .expect("the first push phases the lineage");
        assert_eq!(status, StatusCode::OK);

        // The real-project case: one model's spaces actually live in "Future".
        let (status, body) = ingest_spaces(
            State(state.clone()),
            Json(spaces_upload("me", "2026-09-06T01:00:00Z", Some("Future"), vec![make_room("s2", "S")])),
        )
        .await
        .expect("a disagreeing spaces push is quarantined, never refused");

        assert_eq!(status, StatusCode::ACCEPTED);
        assert!(!body.accepted);
        assert!(body.models[0].quarantined.is_some(), "the model must say why it did not go live");

        let key = ModelKey { project_id: "p1".to_string(), model_id: "me".to_string() };
        let pending = state.pending_spaces_snapshot(&key).unwrap().expect("the quarantined push is readable");
        assert_eq!(pending.phase.as_deref(), Some("Future"));
        assert_eq!(pending.spaces.len(), 1);
        assert!(
            state.pending_snapshot(&key).unwrap().is_none(),
            "a quarantined spaces push must not occupy the rooms slot"
        );
    }

    /// Promoting re-phases the lineage, which is the escape hatch a services
    /// model would not otherwise have: it holds no rooms, so the openings
    /// message's "re-phase with a rooms push first" is advice it cannot take.
    #[tokio::test]
    async fn test_promoting_a_spaces_push_rephases_a_model_with_no_rooms() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let key = ModelKey { project_id: "p1".to_string(), model_id: "me".to_string() };

        let _live = ingest_spaces(
            State(state.clone()),
            Json(spaces_upload(
                "me",
                "2026-09-06T00:00:00Z",
                Some("New Construction"),
                vec![make_room("s1", "S")],
            )),
        )
        .await
        .unwrap();
        let _quarantined = ingest_spaces(
            State(state.clone()),
            Json(spaces_upload("me", "2026-09-06T01:00:00Z", Some("Future"), vec![make_room("s2", "S")])),
        )
        .await
        .unwrap();

        let promoted = state.promote_pending_spaces_snapshot(&key).unwrap().expect("something was pending");
        assert_eq!(promoted.phase.as_deref(), Some("Future"));
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("Future"), "the lineage moved");
        assert!(state.pending_spaces_snapshot(&key).unwrap().is_none(), "the quarantine is cleared");
    }

    /// An unphased push stays a 422 for spaces exactly as for every other
    /// entity: it was never filtered, so there is nothing worth activating.
    /// Quarantine is for a *different* phase, never for no phase.
    #[tokio::test]
    async fn test_an_unphased_spaces_push_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let error = ingest_spaces(
            State(state),
            Json(spaces_upload("me", "2026-09-06T00:00:00Z", None, vec![make_room("s1", "S")])),
        )
        .await
        .expect_err("an unphased push is refused");

        assert_eq!(error.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(error.1.contains("phase"), "the message must name what is missing: {}", error.1);
    }

    /// One registered project with one room, for the conditional-request tests.
    fn state_with_one_room(taken_at: &str) -> Shared {
        let payload = RoomPayload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
            snapshot: Snapshot { taken_at: taken_at.to_string() },
            phase: None,
            model_to_shared: None,
            room_boundary: None,
            levels: vec![Level { id: "l1".to_string(), name: "Level 1".to_string(), elevation: 0.0 }],
            rooms: vec![make_room("r1", "Room A")],
        };
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        state.set_snapshot(payload).unwrap();
        state
    }

    fn if_none_match(etag: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
        headers
    }

    /// The round trip the viewer's poll actually performs: a 200 hands out an
    /// `ETag`, and sending it straight back returns 304 with no body. This is
    /// the whole saving — an idle poll must not cost an assemble.
    #[tokio::test]
    async fn test_get_rooms_answers_304_to_its_own_etag() {
        let state = state_with_one_room("2026-01-01T00:00:00Z");

        let first = get_rooms(State(state.clone()), HeaderMap::new(), Query(unscoped_query())).await.unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        let etag = first
            .headers()
            .get(header::ETAG)
            .expect("a 200 must carry a tag")
            .to_str()
            .unwrap()
            .to_string();

        let second = get_rooms(State(state), if_none_match(&etag), Query(unscoped_query())).await.unwrap();

        assert_eq!(second.status(), StatusCode::NOT_MODIFIED);
        let bytes = axum::body::to_bytes(second.into_body(), usize::MAX).await.unwrap();
        assert!(bytes.is_empty(), "a 304 carries no body — that is the point");
    }

    /// A push moves the tag, so a client holding the old one gets a real body.
    /// The failure this rules out is the only *dangerous* direction: a cursor
    /// that kept matching would freeze the viewer on a stale plan indefinitely,
    /// where the opposite error merely costs one needless download.
    #[tokio::test]
    async fn test_get_rooms_etag_moves_on_a_push() {
        let state = state_with_one_room("2026-01-01T00:00:00Z");
        let first = get_rooms(State(state.clone()), HeaderMap::new(), Query(unscoped_query())).await.unwrap();
        let etag = first.headers().get(header::ETAG).unwrap().to_str().unwrap().to_string();

        let mut newer = RoomPayload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
            snapshot: Snapshot { taken_at: "2026-02-02T00:00:00Z".to_string() },
            phase: None,
            model_to_shared: None,
            room_boundary: None,
            levels: vec![Level { id: "l1".to_string(), name: "Level 1".to_string(), elevation: 0.0 }],
            rooms: vec![make_room("r1", "Room A")],
        };
        newer.rooms.push(make_room("r2", "Room B"));
        state.set_snapshot(newer).unwrap();

        let after = get_rooms(State(state), if_none_match(&etag), Query(unscoped_query())).await.unwrap();

        assert_eq!(after.status(), StatusCode::OK, "the pushed snapshot must not hide behind the old tag");
    }

    /// A settings save moves the tag too, and that is the half a snapshot
    /// cursor cannot see: policy decides ownership, attribution, labels and the
    /// reference join, so a changed policy rewrites every row while every
    /// snapshot id stays exactly where it was. Before the registry carried a
    /// revision this request was answered 304, over the old body, until the
    /// next push -- the one direction `scope_cursor` may never be wrong in.
    #[tokio::test]
    async fn test_get_rooms_etag_moves_on_a_settings_change() {
        let state = state_with_one_room("2026-01-01T00:00:00Z");
        let first = get_rooms(State(state.clone()), HeaderMap::new(), Query(unscoped_query())).await.unwrap();
        let etag = first.headers().get(header::ETAG).unwrap().to_str().unwrap().to_string();

        // What a save installs: the same bundles, rebuilt from settings files
        // whose bytes changed (`bootstrap::load_project_settings_dir`).
        state.swap_registry(crate::state::SettingsRegistry::new(single_project("p1"), None, 0x5eed_1234));

        let after = get_rooms(State(state), if_none_match(&etag), Query(unscoped_query())).await.unwrap();

        assert_eq!(after.status(), StatusCode::OK, "a settings change must not hide behind the old tag");
    }

    /// A tag issued for one scope must not satisfy a request for another. The
    /// data cursor is identical across these two — same store, same snapshots —
    /// so only the scope going into the tag separates them, and the viewer
    /// compares tags in JavaScript across a scope change rather than relying on
    /// HTTP's per-URL validation.
    #[tokio::test]
    async fn test_get_rooms_etag_is_scoped_to_the_request() {
        let state = state_with_one_room("2026-01-01T00:00:00Z");
        let unscoped = get_rooms(State(state.clone()), HeaderMap::new(), Query(unscoped_query())).await.unwrap();
        let etag = unscoped.headers().get(header::ETAG).unwrap().to_str().unwrap().to_string();

        let scoped = RoomsQuery { building: Some("B01".to_string()), ..unscoped_query() };
        let response = get_rooms(State(state), if_none_match(&etag), Query(scoped)).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK, "a building filter is a different entity");
    }

    /// An empty store answers 204 and issues **no** tag. Tagging "nothing"
    /// would let the first real push be answered 304 — the viewer would sit on
    /// "waiting for data" through a successful import.
    #[tokio::test]
    async fn test_get_rooms_204_carries_no_etag() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let response = get_rooms(State(state), HeaderMap::new(), Query(unscoped_query())).await.unwrap();

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(response.headers().get(header::ETAG).is_none());
    }

    fn adjacency_query(wall_max: Option<&str>) -> AdjacencyQuery {
        AdjacencyQuery { building: None, milestone: None, wall_max: wall_max.map(str::to_string) }
    }

    fn connectivity_query(from: Option<&str>, to: Option<&str>) -> ConnectivityQuery {
        ConnectivityQuery {
            height_mm: None,
            height_property: None,
            width_mm: None,
            frame_mm: None,
            building: None,
            milestone: None,
            door_filter: None,
            from: from.map(str::to_string),
            from_model: None,
            to: to.map(str::to_string),
            to_model: None,
            from_x: None,
            from_y: None,
            to_x: None,
            to_y: None,
            metric: None,
            method: None,
            detail: None,
        }
    }

    /// Connectivity answers an empty store like `/rooms` and `/adjacency`: 204.
    #[tokio::test]
    async fn test_get_connectivity_returns_204_when_store_empty() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let response =
            get_project_connectivity(State(state), Path("p1".to_string()), Query(connectivity_query(None, None)))
                .await
                .expect("204 is not an error");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    /// A route with one end is the caller's mistake: 400, and the message says
    /// what was missing.
    #[tokio::test]
    async fn test_get_connectivity_rejects_half_a_route_with_400() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let (status, message) =
            get_project_connectivity(State(state), Path("p1".to_string()), Query(connectivity_query(Some("r1"), None)))
                .await
                .expect_err("one end is not a route");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("from") && message.contains("to"), "{message}");
    }

    /// Adjacency mirrors `/rooms` and `/areas` on the empty store: 204, and
    /// body-less, so the same poll-shaped client handling works for all three.
    #[tokio::test]
    async fn test_get_adjacency_returns_204_when_store_empty() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let response = get_project_adjacency(State(state), Path("p1".to_string()), Query(adjacency_query(None)))
            .await
            .expect("204 is not an error");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    /// **400, not 422.** This is the one behaviour that lives purely at the HTTP
    /// seam, and it is the status the handover originally got wrong: in this
    /// codebase 422 is the *ingest* status (a schema mismatch, a malformed
    /// `taken_at`), while a caller-fault read parameter travels as
    /// `ServiceError::Invalid` and maps to 400 — exactly how `/rooms` answers a
    /// malformed `?filter=`. The message goes back verbatim, because "which
    /// value, and why" is the useful part.
    #[tokio::test]
    async fn test_get_adjacency_rejects_out_of_range_wall_max_with_400() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, message) =
            get_project_adjacency(State(state), Path("p1".to_string()), Query(adjacency_query(Some("99"))))
                .await
                .expect_err("99 ft is not a wall");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("99"), "the message names the offending value: {message}");
    }

    /// An unparseable tolerance is rejected here rather than by axum's own
    /// `Query` deserialization — which is the entire reason the field is typed
    /// `Option<String>`. Taken as `Option<f64>` this request would never reach
    /// the handler, and the client would get axum's wording instead of a message
    /// that knows what a wall tolerance is.
    #[tokio::test]
    async fn test_get_adjacency_rejects_unparseable_wall_max_here() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (status, message) =
            get_project_adjacency(State(state), Path("p1".to_string()), Query(adjacency_query(Some("abc"))))
                .await
                .expect_err("not a number");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("abc"), "the message quotes what was sent: {message}");
    }

    /// Zero is a *valid* tolerance — the wall-centreline case, and the more
    /// common of the two boundary regimes. It must reach the service, not be
    /// rejected as "non-positive" or silently treated as "unset" (which would
    /// substitute the 1.5 ft default and quietly answer a different question).
    #[tokio::test]
    async fn test_get_adjacency_accepts_zero_wall_max() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        state
            .set_snapshot(RoomPayload {
                schema_version: SUPPORTED_SCHEMA,
                project: Project { id: "p1".to_string(), name: "P".to_string() },
                model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
                snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
                phase: Some("New Construction".to_string()),
                model_to_shared: None,
                room_boundary: None,
                levels: vec![Level { id: "1".to_string(), name: "L".to_string(), elevation: 0.0 }],
                rooms: vec![make_room("r1", "Room 1")],
            })
            .unwrap();

        let response = get_project_adjacency(State(state), Path("p1".to_string()), Query(adjacency_query(Some("0"))))
            .await
            .expect("zero is a real tolerance");
        assert_eq!(response.status(), StatusCode::OK);
    }

    /// The query-string seam: a predicate's own `=` must survive
    /// deserialization. `form_urlencoded` splits each pair at its FIRST `=`,
    /// so `?filter=Department=Cardiology` arrives as the value
    /// "Department=Cardiology" rather than being truncated -- the reason the
    /// grammar can use `=` as an operator in a query param at all.
    #[test]
    fn test_rooms_query_keeps_operators_in_the_filter_value() {
        let uri: axum::http::Uri = "/rooms?project=p1&filter=Department=Cardiology,Area%3E20".parse().unwrap();
        let Query(query) = Query::<RoomsQuery>::try_from_uri(&uri).expect("must deserialize");

        assert_eq!(query.project.as_deref(), Some("p1"));
        assert_eq!(query.filter.as_deref(), Some("Department=Cardiology,Area>20"));
        let filter =
            rooms::RoomFilter::parse_query(query.filter.as_deref().unwrap(), &Default::default()).expect("must parse");
        assert!(!filter.is_empty());
    }

    /// A malformed `?filter=` predicate is a 400 carrying the parser's
    /// message -- the whole point of the message-bearing error type, since a
    /// bare status would leave a client unable to tell a typo from a filter
    /// that legitimately matched nothing.
    #[tokio::test]
    async fn test_get_rooms_rejects_malformed_filter() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let query = RoomsQuery { filter: Some("Department".to_string()), ..unscoped_query() };
        let (status, message) = get_rooms(State(state), HeaderMap::new(), Query(query))
            .await
            .expect_err("no operator in the predicate");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            message.contains("no operator"),
            "the parser's reason must reach the caller, got {message:?}"
        );
    }

    /// A project filter matching nothing still returns 200 with empty
    /// arrays -- distinct from a truly empty store.
    #[tokio::test]
    async fn test_get_rooms_empty_filter_result_is_200_not_204() {
        let payload = RoomPayload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            model_to_shared: None,
            room_boundary: None,
            levels: vec![Level { id: "l1".to_string(), name: "Level 1".to_string(), elevation: 0.0 }],
            rooms: vec![make_room("r1", "Room A")],
        };
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        state.set_snapshot(payload).unwrap();

        let query = RoomsQuery { project: Some("nonexistent".to_string()), ..unscoped_query() };
        let response = get_rooms(State(state), HeaderMap::new(), Query(query)).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(body["rooms"].as_array().unwrap().is_empty());
    }

    /// The doors counterpart of `test_get_rooms_empty_filter_result_is_200_not_204`,
    /// added with the scoped store read that made it fragile: the "nothing has
    /// ever been pushed" 204 used to fall out of the merge read being empty, and
    /// a read narrowed to an unknown project is empty for a completely different
    /// reason. Both assemblers now ask the index instead.
    #[tokio::test]
    async fn test_get_doors_unknown_project_is_200_not_204() {
        let state = state_with_one_room("2026-01-01T00:00:00Z");
        state
            .set_door_snapshot(crate::contract::DoorPayload {
                schema_version: crate::contract::SUPPORTED_DOOR_SCHEMA,
                project: Project { id: "p1".to_string(), name: "P".to_string() },
                model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
                snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
                phase: None,
                model_to_shared: None,
                levels: vec![],
                doors: vec![],
            })
            .unwrap();

        let query = DoorsQuery {
            project: Some("nonexistent".to_string()),
            building: None,
            milestone: None,
            filter: None,
            storey_elevations: None,
            storey_level_ids: None,
        };
        let response = get_doors(State(state), HeaderMap::new(), Query(query)).await.unwrap();

        assert_eq!(
            response.status(),
            StatusCode::OK,
            "the store has data; this question just has an empty answer"
        );
    }

    /// A project/model id that could escape the storage root as a path
    /// component -- or a `taken_at` that isn't an RFC3339 UTC date-time
    /// (which rules out anything path-shaped) -- is rejected 422 before
    /// anything is written: ids become `root/<project_id>/<model_id>` and
    /// `taken_at` becomes the snapshot filename in `FsStore`.
    #[tokio::test]
    async fn test_ingest_rooms_rejects_path_unsafe_identity() {
        let good_ts = "2026-01-01T00:00:00Z";
        let cases = [
            ("../escape", good_ts),
            ("a/b", good_ts),
            ("a\\b", good_ts),
            ("  ", good_ts),
            ("m1", "..\\..\\evil"),
            ("m1", "2026/01/01"),
            ("m1", "2026-01-01T00:00:00+10:00"), // parses, but not UTC
        ];
        for (model_id, taken_at) in cases {
            let upload = rooms_upload(model_id, taken_at, Some("New Construction"), vec![]);
            let state: Shared =
                std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

            let result = ingest_rooms(State(state), Json(upload)).await;
            match result {
                Err((status, msg)) => {
                    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "model {model_id:?} taken_at {taken_at:?}");
                    assert!(
                        msg.contains("unsafe") || msg.contains("RFC3339") || msg.contains("UTC"),
                        "message names the problem: {msg}"
                    );
                }
                Ok(_) => panic!("expected 422 for model {model_id:?} taken_at {taken_at:?}"),
            }
        }

        // A normal ISO timestamp (with its `:`) still passes, and is echoed
        // back untouched. Carries a room because `reject_empty_rooms` refuses an
        // empty push outright -- the identity cases above still reach their own
        // 422 first, since `validate_ingest` runs before the room count is
        // looked at.
        let upload = rooms_upload("m1", good_ts, Some("New Construction"), vec![make_room("r1", "Room 1")]);
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let (status, Json(body)) = ingest_rooms(State(state), Json(upload)).await.unwrap();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.snapshot_taken_at, good_ts);
        assert!(!body.snapshot_id_generated);
    }

    /// One upload for the phase tests, phase supplied per case.
    fn phase_payload(model: &str, ts: &str, phase: Option<&str>) -> RoomsUpload {
        rooms_upload(model, ts, phase, vec![make_room("r1", "Room A")])
    }

    fn phase_state() -> Shared {
        std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None))
    }

    /// Row 1 of the ingest table: a push with no phase is refused outright,
    /// against an unphased lineage as much as a phased one. It means a producer
    /// predating phase support, whose rooms were never filtered to a phase —
    /// unfiltered mixed-phase content, which is the thing phasing exists to keep
    /// out. The message has to say so, or the operator debugs the wrong thing.
    #[tokio::test]
    async fn test_ingest_rejects_a_push_with_no_phase() {
        let state = phase_state();

        let (status, message) =
            ingest_rooms(State(state.clone()), Json(phase_payload("m1", "2026-01-01T00:00:00Z", None)))
                .await
                .expect_err("an unphased push is refused");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("no phase"), "the message names the cause: {message}");
        assert!(message.contains("extractor"), "and points at the producer: {message}");

        // Nothing was stored -- neither live nor quarantined.
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert!(state.list_snapshot_ids(&key).unwrap().is_empty());
        assert!(state.pending_snapshot(&key).unwrap().is_none(), "a refused push is not quarantined");
    }

    /// A whitespace-only phase is the same case as an absent one: `normalize_phase`
    /// collapses it, so it cannot sneak past the check as a phase literally
    /// named "   ".
    #[tokio::test]
    async fn test_ingest_treats_a_blank_phase_as_absent() {
        let state = phase_state();
        let (status, _) = ingest_rooms(State(state), Json(phase_payload("m1", "2026-01-01T00:00:00Z", Some("   "))))
            .await
            .expect_err("a blank phase is no phase");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }

    /// Rows 2 and 3: the first phased push sets the lineage's phase, and a later
    /// push naming the same phase joins it. Agreement folds whitespace and case,
    /// so a differently-typed but identical phase is not a disagreement.
    #[tokio::test]
    async fn test_ingest_sets_lineage_phase_then_accepts_agreeing_pushes() {
        let state = phase_state();
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };

        let (status, Json(body)) = ingest_rooms(
            State(state.clone()),
            Json(phase_payload("m1", "2026-01-01T00:00:00Z", Some("New Construction"))),
        )
        .await
        .expect("the first phased push is accepted");
        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert!(body.models[0].quarantined.is_none());
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));

        // Same phase, typed differently -- still the same phase.
        let (status, Json(body)) = ingest_rooms(
            State(state.clone()),
            Json(phase_payload("m1", "2026-01-02T00:00:00Z", Some("  NEW CONSTRUCTION "))),
        )
        .await
        .expect("an agreeing push is accepted");
        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        // The lineage keeps the *first* push's casing; later spellings don't
        // rewrite it.
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));
    }

    /// The project list carries each model's phase, so the exporter preselects it with no request per project.
    #[tokio::test]
    async fn test_project_list_carries_the_phase_each_model_holds() {
        let state = phase_state();
        let (status, _) =
            ingest_rooms(State(state.clone()), Json(phase_payload("m1", "2026-01-01T00:00:00Z", Some("Future"))))
                .await
                .expect("the first phased push is accepted");
        assert_eq!(status, StatusCode::OK);
        let summary = |id: &str| crate::settings_api::ProjectFileSummary {
            file: format!("{id}.toml"),
            project_id: Some(id.to_string()),
            name: None,
            is_default: false,
            reference_sources: vec![],
            tag_type_code: None,
            error: None,
            model_phases: Default::default(),
        };
        let mut files = vec![summary("p1"), summary("never-pushed")];
        crate::settings_api::fill_model_phases(&state, &mut files);
        assert_eq!(files[0].model_phases.get("m1").map(String::as_str), Some("Future"));
        assert!(files[1].model_phases.is_empty(), "a project nothing was pushed to has no phases");
    }

    /// Row 4: a push naming a genuinely different phase is stored but not live.
    /// 202 rather than 200 (accepted, not acted upon) and `accepted: false`, so
    /// a producer that ignores the reason string still knows it did not land.
    /// The live snapshot and the lineage's phase are both untouched.
    #[tokio::test]
    async fn test_ingest_quarantines_a_differently_phased_push() {
        let state = phase_state();
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let _ = ingest_rooms(
            State(state.clone()),
            Json(phase_payload("m1", "2026-01-01T00:00:00Z", Some("New Construction"))),
        )
        .await
        .expect("first push");

        let (status, Json(body)) =
            ingest_rooms(State(state.clone()), Json(phase_payload("m1", "2026-06-01T00:00:00Z", Some("Existing"))))
                .await
                .expect("a disagreeing push is kept, not refused");

        assert_eq!(status, StatusCode::ACCEPTED, "202: stored, not acted upon");
        assert!(!body.accepted, "it did not go live");
        let reason = body.models[0].quarantined.clone().expect("a quarantined push says why");
        assert!(
            reason.contains("Existing") && reason.contains("New Construction"),
            "names both phases: {reason}"
        );

        // The model is unchanged: same phase, same latest snapshot.
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));
        assert_eq!(state.list_snapshot_ids(&key).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        // But the push is retrievable for promotion.
        let pending = state.pending_snapshot(&key).unwrap().expect("quarantined");
        assert_eq!(pending.phase.as_deref(), Some("Existing"));
    }

    /// The streamed route applies the identical rule, and applies it from the
    /// envelope line alone -- a push that will be refused costs the producer one
    /// line, not the whole upload. Both routes share `decide_phase` precisely so
    /// they cannot drift on this.
    #[tokio::test]
    async fn test_stream_ingest_rejects_an_unphased_envelope() {
        let state = phase_state();
        let body = concat!(
            r#"{"schema_version":7,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-01-01T00:00:00Z"},"#,
            r#""models":[{"id":"m1","name":"M","source":"revit","levels":[]}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"r1","name":"Room A","level_id":"1","loops":[]}"#,
            "\n",
        );

        let (status, message) = ingest_rooms_stream(State(state), Body::from(body))
            .await
            .expect_err("an unphased streamed push is refused too");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("no phase"), "same message as the buffered route: {message}");
    }

    /// The ingest response's JSON keys are the producer-facing contract (the
    /// pyRevit client reads this body), so they're asserted as *text*: the
    /// Rust-side assertions elsewhere in this module would survive a rename
    /// that silently broke every consumer.
    #[test]
    fn test_ingest_response_wire_keys() {
        let json = serde_json::to_string(&IngestResponse {
            accepted: true,
            room_count: 26,
            snapshot_taken_at: "2026-07-15T11:18:58.186000Z".to_string(),
            snapshot_id_generated: false,
            models: vec![ModelIngestResult {
                model_id: "m1".to_string(),
                room_count: 26,
                room_boundary: RoomBoundary::FinishFace,
                quarantined: None,
            }],
        })
        .unwrap();

        assert!(json.contains(r#""snapshot_id_generated":false"#), "unexpected wire shape: {json}");
        // An accepted response is byte-for-byte what it always was: the
        // quarantine key is absent, not present-and-null.
        assert!(!json.contains("quarantined"), "an accepted push carries no quarantine key: {json}");
        assert!(json.contains(r#""snapshot_taken_at":"2026-07-15T11:18:58.186000Z""#));
        assert!(json.contains(r#""room_count":26"#));
        // The snake_case spellings are the producer-facing contract too: an
        // extractor sends `"room_boundary": "finish_face"` and reads it back.
        assert!(json.contains(r#""room_boundary":"finish_face""#), "unexpected wire shape: {json}");
        // The per-model block is the producer-facing half of a multi-model
        // push: a run that sent three documents reads here which of them
        // landed, and under what regime.
        assert!(json.contains(r#""model_id":"m1""#), "unexpected wire shape: {json}");
    }

    /// A blank (or omitted -- serde defaults it to blank) snapshot id is no
    /// longer an error: the server mints one and the response carries it, so
    /// the pusher can attach follow-up uploads to the same snapshot.
    #[tokio::test]
    async fn test_ingest_rooms_generates_snapshot_id_when_blank() {
        let upload = rooms_upload("m1", "", Some("New Construction"), vec![make_room("r1", "Room A")]);
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (_, Json(body)) = ingest_rooms(State(state.clone()), Json(upload)).await.unwrap();

        assert!(body.snapshot_id_generated);
        assert!(crate::contract::validate_snapshot_id(&body.snapshot_taken_at).is_ok());
        // The store keyed the push under exactly the id the response reports.
        let key = crate::state::ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert_eq!(state.list_snapshot_ids(&key).unwrap(), vec![body.snapshot_taken_at.clone()]);
    }

    /// A push for a project with no registered settings (and no default
    /// bundle) is rejected 422, not silently stored -- pairs with
    /// `assemble_rooms`'s "skip on read" for the same case.
    #[tokio::test]
    async fn test_ingest_rooms_rejects_unregistered_project() {
        let upload = rooms_upload_for(
            "unregistered",
            "m1",
            "2026-01-01T00:00:00Z",
            Some("New Construction"),
            vec![make_room("r1", "Room A")],
        );
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let result = ingest_rooms(State(state), Json(upload)).await;
        match result {
            Err((status, _)) => assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY),
            Ok(_) => panic!("expected 422 for an unregistered project"),
        }
    }

    /// A push carrying a `model_to_shared` is accepted and the transform is
    /// stored on the snapshot verbatim -- it rides the envelope end to end.
    #[tokio::test]
    async fn test_ingest_rooms_stores_model_to_shared() {
        let matrix = [
            0.9704980833640151,
            -0.2411088347339701,
            0.2411088347339701,
            0.9704980833640151,
            945737.6,
            20545096.5,
        ];
        let mut upload =
            rooms_upload("m1", "2026-01-01T00:00:00Z", Some("New Construction"), vec![make_room("r1", "Room A")]);
        upload.models[0].envelope.model_to_shared = Some(ModelToShared { matrix });
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let _ = ingest_rooms(State(state.clone() as Shared), Json(upload)).await.expect("accepted");

        let stored = state.all_snapshots(None).unwrap();
        let (_, payload) = stored.iter().find(|(k, _)| k.model_id == "m1").expect("stored");
        // Compared with tolerance, not bit-exactly: storage takes bytes now, so
        // even `MemStore` round-trips the payload through JSON, and a ~1e7 grid
        // coordinate picks up ULP-scale drift crossing that boundary. Absolute
        // 1e-6 is sub-micron in feet. Same reason (and same tolerance) as
        // `contract::tests::test_model_to_shared_round_trips_and_defaults_to_none`
        // — what this test is about is that the transform survives ingest at
        // all, not that f64 is exact through serde.
        let stored_matrix = payload.model_to_shared.expect("carried through").matrix;
        for (a, b) in stored_matrix.iter().zip(matrix.iter()) {
            assert!((a - b).abs() < 1e-6, "transform drifted through storage: {a} vs {b}");
        }
    }

    /// A `model_to_shared` whose linear part isn't a pure rotation (here a 2×
    /// scale, |det| = 4) is still *accepted* -- the drift is a `tracing::warn!`,
    /// never a 422 (advisory only; the geometry still stores and renders).
    #[tokio::test]
    async fn test_ingest_rooms_accepts_non_rigid_model_to_shared() {
        let mut upload =
            rooms_upload("m1", "2026-01-01T00:00:00Z", Some("New Construction"), vec![make_room("r1", "Room A")]);
        upload.models[0].envelope.model_to_shared = Some(ModelToShared { matrix: [2.0, 0.0, 0.0, 2.0, 0.0, 0.0] });
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let (_, Json(body)) = ingest_rooms(State(state), Json(upload)).await.expect("accepted despite det drift");
        assert!(body.accepted);
    }

    /// A declared `room_boundary` rides the envelope through **both** ingest
    /// routes and lands on the stored snapshot. The streamed half is the one
    /// worth testing: it rebuilds a `RoomPayload` field by field from the
    /// envelope line, so a forgotten field there is a silent regime downgrade
    /// on exactly the large models most likely to use that route.
    #[tokio::test]
    async fn test_ingest_stores_room_boundary_on_both_routes() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));

        let mut buffered = rooms_upload(
            "buffered",
            "2026-01-01T00:00:00Z",
            Some("New Construction"),
            vec![make_room("r1", "Room A")],
        );
        buffered.models[0].envelope.room_boundary = Some(RoomBoundary::FinishFace);
        let _ = ingest_rooms(State(state.clone() as Shared), Json(buffered)).await.expect("accepted");

        let body = concat!(
            r#"{"schema_version":7,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-01-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"streamed","name":"M","source":"revit","room_boundary":"centreline","levels":[]}]}"#,
            "
",
            r#"{"model_id":"streamed","id":"r1","name":"Room A","level_id":"1","loops":[]}"#,
            "\n",
        );
        let _ = ingest_rooms_stream(State(state.clone() as Shared), Body::from(body))
            .await
            .expect("accepted");

        let stored = state.all_snapshots(None).unwrap();
        let of = |model: &str| stored.iter().find(|(k, _)| k.model_id == model).expect("stored").1.room_boundary;
        assert_eq!(of("buffered"), Some(RoomBoundary::FinishFace));
        assert_eq!(of("streamed"), Some(RoomBoundary::Centreline), "the stream path carries it too");
    }

    // ---------- the multi-model push ----------

    /// **The change this all exists for: one push, several models, one snapshot
    /// each.**
    ///
    /// The bucket is a transport shape and must not become a storage one — every
    /// model keeps its own lineage, its own `levels`, and its own place in the
    /// `(project, model)` key everything downstream reads. What it gains is one
    /// shared `taken_at`, which is how "these documents were read together"
    /// becomes expressible at all.
    #[tokio::test]
    async fn test_one_push_decomposes_into_a_snapshot_per_model() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            models: vec![
                room_model("arch", vec![make_room("r1", "Ward 1")]),
                room_model("struct", vec![make_room("r1", "Core"), make_room("r2", "Riser")]),
            ],
        };

        let (status, Json(body)) = ingest_rooms(State(state.clone() as Shared), Json(upload)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert_eq!(body.room_count, 3, "the total is across the run");
        assert_eq!(body.models.len(), 2);
        assert_eq!(body.models[0].model_id, "arch");
        assert_eq!(body.models[0].room_count, 1);
        assert_eq!(body.models[1].room_count, 2);

        // Two lineages, not one — and the same room id under each is two
        // different rooms, which is the invariant a stored bucket would break.
        let arch = ModelKey { project_id: "p1".into(), model_id: "arch".into() };
        let structural = ModelKey { project_id: "p1".into(), model_id: "struct".into() };
        assert_eq!(state.list_snapshot_ids(&arch).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        assert_eq!(state.list_snapshot_ids(&structural).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        let stored = state.all_snapshots(None).unwrap();
        let of = |m: &str| stored.iter().find(|(k, _)| k.model_id == m).expect("stored").1.rooms.len();
        assert_eq!(of("arch"), 1);
        assert_eq!(of("struct"), 2);
    }

    /// One model quarantined does not hold back its siblings. The disagreement
    /// is a fact about that model's lineage and says nothing about the rest of
    /// the run, so the others go live and only the push-level `accepted` turns
    /// false — with 202 so a producer reading the status alone still knows.
    #[tokio::test]
    async fn test_one_model_quarantined_does_not_stop_its_siblings() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        // `arch` is fixed to New Construction by a first push; `struct` is new.
        let _ = ingest_rooms(
            State(state.clone() as Shared),
            Json(rooms_upload(
                "arch",
                "2026-01-01T00:00:00Z",
                Some("New Construction"),
                vec![make_room("r1", "A")],
            )),
        )
        .await
        .expect("first push");

        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-02-01T00:00:00Z".to_string() },
            phase: Some("Existing".to_string()),
            models: vec![
                room_model("arch", vec![make_room("r1", "A")]),
                room_model("struct", vec![make_room("r1", "S")]),
            ],
        };
        let (status, Json(body)) = ingest_rooms(State(state.clone() as Shared), Json(upload)).await.expect("stored");

        assert_eq!(status, StatusCode::ACCEPTED, "202: not every model went live");
        assert!(!body.accepted);
        assert!(body.models[0].quarantined.is_some(), "arch disagrees about phase");
        assert!(body.models[1].quarantined.is_none(), "struct had no lineage to disagree with");

        // arch is untouched and its push is promotable; struct is live.
        let arch = ModelKey { project_id: "p1".into(), model_id: "arch".into() };
        let structural = ModelKey { project_id: "p1".into(), model_id: "struct".into() };
        assert_eq!(state.list_snapshot_ids(&arch).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        assert!(state.pending_snapshot(&arch).unwrap().is_some());
        assert_eq!(state.model_phase(&structural).unwrap().as_deref(), Some("Existing"));
    }

    /// A push declaring the same model twice is refused. Whichever block stored
    /// last would win and the other's rooms would vanish in silence, and merging
    /// them would mean guessing which of two `levels` lists the producer meant.
    #[tokio::test]
    async fn test_a_model_declared_twice_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            models: vec![
                room_model("arch", vec![make_room("r1", "A")]),
                room_model("arch", vec![make_room("r2", "B")]),
            ],
        };

        let (status, message) = ingest_rooms(State(state.clone()), Json(upload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("more than once"), "{message}");
        assert!(state.all_snapshots(None).unwrap().is_empty(), "nothing stored");
    }

    /// A push declaring no models at all is refused: a push exists because a run
    /// exported at least one document.
    #[tokio::test]
    async fn test_a_push_with_no_models_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            models: vec![],
        };

        let (status, message) = ingest_rooms(State(state), Json(upload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("declares no models"), "{message}");
    }

    /// **A room line naming an undeclared model is refused, never filed
    /// anywhere.** Room ids are unique only within a model, so quietly putting
    /// it under some other lineage would make it resolve against real-looking
    /// rooms instead of failing — the failure mode the per-line `model_id`
    /// exists to make impossible.
    #[tokio::test]
    async fn test_a_room_line_naming_an_undeclared_model_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let body = concat!(
            r#"{"schema_version":7,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-01-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"arch","name":"M","source":"revit","levels":[]}]}"#,
            "\n",
            r#"{"model_id":"struct","id":"r1","name":"Room A","level_id":"1","loops":[]}"#,
            "\n",
        );

        let (status, message) = ingest_rooms_stream(State(state.clone()), Body::from(body)).await.unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("struct") && message.contains("arch"), "names both: {message}");
        assert!(state.all_snapshots(None).unwrap().is_empty(), "nothing stored");
    }

    /// The streamed route decomposes identically to the buffered one — two
    /// models interleaved on the wire land in two lineages, each with only its
    /// own rooms. Interleaving is the case worth writing: the producer emits
    /// model by model today, and nothing on the wire says it must.
    #[tokio::test]
    async fn test_streamed_multi_model_push_decomposes_the_same_way() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let body = concat!(
            r#"{"schema_version":7,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-01-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"arch","name":"A","source":"revit","levels":[]},"#,
            r#"{"id":"struct","name":"S","source":"revit","levels":[]}]}"#,
            "\n",
            r#"{"model_id":"arch","id":"r1","name":"Ward","level_id":"1","loops":[]}"#,
            "\n",
            r#"{"model_id":"struct","id":"r1","name":"Core","level_id":"1","loops":[]}"#,
            "\n",
            r#"{"model_id":"arch","id":"r2","name":"Store","level_id":"1","loops":[]}"#,
            "\n",
        );

        let (status, Json(body)) = ingest_rooms_stream(State(state.clone() as Shared), Body::from(body))
            .await
            .expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.room_count, 3);

        let stored = state.all_snapshots(None).unwrap();
        let of = |m: &str| {
            let (_, p) = stored.iter().find(|(k, _)| k.model_id == m).expect("stored");
            p.rooms.iter().map(|r| r.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            of("arch"),
            vec!["Ward".to_string(), "Store".to_string()],
            "in wire order, and only arch's"
        );
        assert_eq!(of("struct"), vec!["Core".to_string()]);
    }

    /// **One empty model refuses the whole push, and publishes none of it.**
    ///
    /// The property the check-all-then-commit split in `finish_rooms` exists
    /// for. Elements now go to disk as they are read, so by the time the empty
    /// model is recognised the *other* models have already been written -- and
    /// committing them before discovering the fault would leave half a run live
    /// under a snapshot id that claims the whole run was read together.
    ///
    /// The sinks are dropped instead, and a dropped sink leaves no trace.
    #[tokio::test]
    async fn test_one_empty_model_refuses_the_whole_push_and_stores_nothing() {
        let dir = std::env::temp_dir().join(format!("roommate-handler-empty-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::storage::FsStore::new(dir.clone()).unwrap();
        let state = std::sync::Arc::new(AppState::new(Box::new(store), single_project("p1"), None));

        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            models: vec![
                room_model("full", vec![make_room("r1", "Ward")]),
                room_model("empty", vec![]),
            ],
        };

        let (status, message) = ingest_rooms(State(state.clone() as Shared), Json(upload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("contains no rooms"), "{message}");
        assert!(message.contains("empty"), "names the offending model: {message}");

        // Neither model landed -- not even the one whose rooms were written.
        assert!(state.all_snapshots(None).unwrap().is_empty(), "nothing was published");
        let full = ModelKey { project_id: "p1".into(), model_id: "full".into() };
        assert!(state.list_snapshot_ids(&full).unwrap().is_empty(), "the good model was discarded too");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The streamed rooms path writes one element per line and it parses back
    /// unchanged -- properties, geometry and envelope intact.
    ///
    /// Worth asserting on the *file* rather than only through a read: the
    /// snapshot is assembled by hand now (an object, a spliced array key, one
    /// element per line, a closing bracket), so a missing comma or a stray one
    /// would produce a file that no read path could ever recover.
    #[tokio::test]
    async fn test_a_streamed_snapshot_is_one_element_per_line_and_parses_back() {
        let dir = std::env::temp_dir().join(format!("roommate-handler-lines-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::storage::FsStore::new(dir.clone()).unwrap();
        let state = std::sync::Arc::new(AppState::new(Box::new(store), single_project("p1"), None));

        let body = concat!(
            r#"{"schema_version":7,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-01-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit","room_boundary":"centreline","#,
            r#""levels":[{"id":"lvl1","name":"Level 1","elevation":0.0}]}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"r1","name":"Ward","level_id":"lvl1","loops":[],"properties":{"Number":{"value":"1","storage_type":"String"}}}"#,
            "\n",
            r#"{"model_id":"m1","id":"r2","name":"Store","level_id":"lvl1","loops":[],"properties":{}}"#,
            "\n",
        );
        let (status, _) = ingest_rooms_stream(State(state.clone() as Shared), Body::from(body))
            .await
            .expect("accepted");
        assert_eq!(status, StatusCode::OK);

        // The stored payload round-trips through the normal read path.
        let stored = state.all_snapshots(None).unwrap();
        let (_, payload) = stored.iter().find(|(k, _)| k.model_id == "m1").expect("stored");
        assert_eq!(payload.rooms.len(), 2);
        assert_eq!(payload.rooms[0].name, "Ward");
        assert_eq!(payload.rooms[1].name, "Store");
        assert_eq!(payload.levels.len(), 1, "the envelope survived the splice");
        assert_eq!(payload.room_boundary, Some(RoomBoundary::Centreline));
        assert_eq!(payload.phase.as_deref(), Some("New Construction"));
        assert_eq!(payload.rooms[0].properties.get("Number").map(|v| v.value.as_str()), Some("1"));

        // And the file itself is one room per line, which is what makes it
        // greppable and what a single long line would have cost.
        let file = dir.join("p1").join("m1").join("2026-01-01T00-00-00Z.json");
        let text = std::fs::read_to_string(&file).expect("snapshot file");
        let room_lines = text.lines().filter(|l| l.contains(r#""level_id""#)).count();
        assert_eq!(room_lines, 2, "one room per line, not one long line:\n{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A quarantined model buffers while its live siblings stream, and both end
    /// up right: the live one is published, the quarantined one is inert and
    /// promotable. The two destinations are the one place `finish_rooms`
    /// branches, so this is what proves the branch.
    #[tokio::test]
    async fn test_a_quarantined_model_and_a_live_one_in_one_push() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        // `arch` is fixed to New Construction; `struct` has no lineage yet.
        let _ = ingest_rooms(
            State(state.clone() as Shared),
            Json(rooms_upload(
                "arch",
                "2026-01-01T00:00:00Z",
                Some("New Construction"),
                vec![make_room("r1", "A")],
            )),
        )
        .await
        .expect("first push");

        let upload = RoomsUpload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: "2026-02-01T00:00:00Z".to_string() },
            phase: Some("Existing".to_string()),
            models: vec![
                room_model("arch", vec![make_room("r1", "A2")]),
                room_model("struct", vec![make_room("r1", "S")]),
            ],
        };
        let (status, Json(body)) = ingest_rooms(State(state.clone() as Shared), Json(upload)).await.expect("stored");
        assert_eq!(status, StatusCode::ACCEPTED);
        assert!(body.models[0].quarantined.is_some(), "arch buffered into quarantine");
        assert!(body.models[1].quarantined.is_none(), "struct streamed live");

        let arch = ModelKey { project_id: "p1".into(), model_id: "arch".into() };
        let pending = state.pending_snapshot(&arch).unwrap().expect("quarantined and promotable");
        assert_eq!(pending.rooms.len(), 1, "the buffered rooms reached the pending slot");
        assert_eq!(pending.rooms[0].name, "A2");
        assert_eq!(pending.phase.as_deref(), Some("Existing"));

        let structural = ModelKey { project_id: "p1".into(), model_id: "struct".into() };
        assert_eq!(
            state.model_phase(&structural).unwrap().as_deref(),
            Some("Existing"),
            "the live one went live"
        );
    }

    // ---------- doors ingest ----------

    fn make_door(id: &str, from_room: Option<&str>, to_room: Option<&str>) -> Opening {
        Opening {
            id: id.to_string(),
            level_id: "1".to_string(),
            loops: vec![],
            from_room: from_room.map(str::to_string),
            to_room: to_room.map(str::to_string),
            // These helpers exercise references and properties, never placement,
            // so `None` here is the honest input rather than a stub: a door with
            // no position and no direction is a state the contract carries.
            insertion_point: None,
            through_wall_normal: None,
            sub_components: Vec::new(),
            type_id: "t1".to_string(),
            type_name: "Single".to_string(),
            properties: BTreeMap::new(),
            type_properties: Default::default(),
        }
    }

    fn door_payload(project: &str, model: &str, ts: &str, phase: Option<&str>) -> DoorsUpload {
        DoorsUpload {
            schema_version: SUPPORTED_DOOR_SCHEMA,
            project: Project { id: project.to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![crate::contract::doors::DoorModelUpload {
                envelope: DoorModelEnvelope {
                    model: Model { id: model.to_string(), name: "M".to_string(), source: "revit".to_string() },
                    model_to_shared: None,
                    levels: vec![],
                },
                doors: vec![make_door("d1", Some("r1"), None)],
            }],
        }
    }

    /// A state whose `p1/m1` lineage already has rooms in `phase` — the
    /// precondition every accepted doors push needs.
    async fn state_with_rooms(phase: Option<&str>) -> Shared {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        state
            .set_snapshot(RoomPayload {
                schema_version: SUPPORTED_SCHEMA,
                project: Project { id: "p1".to_string(), name: "P".to_string() },
                model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
                snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
                phase: phase.map(str::to_string),
                model_to_shared: None,
                room_boundary: None,
                levels: vec![],
                rooms: vec![make_room("r1", "Room A")],
            })
            .unwrap();
        state
    }

    /// The happy path: doors land in their own storage slot, leaving the rooms
    /// snapshot exactly as it was.
    #[tokio::test]
    async fn test_ingest_doors_stores_alongside_rooms() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));

        let (status, body) = ingest_doors(State(state.clone()), Json(payload)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert_eq!(body.door_count, 1);
        assert!(!body.snapshot_id_generated);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored = state
            .all_opening_snapshots::<crate::contract::DoorPayload>(crate::storage::SnapshotKind::Doors, None)
            .unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].1.doors[0].from_room.as_deref(), Some("r1"));
        // The rooms lineage is untouched: same snapshot, same single id.
        assert_eq!(state.list_snapshot_ids(&key).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        assert_eq!(state.list_door_snapshot_ids(&key).unwrap(), vec!["2026-02-01T00:00:00Z".to_string()]);
    }

    /// **An empty rooms push is refused, and this is the regression it guards.**
    ///
    /// On 2026-08-03 an extractor whose phase filter matched nothing sent five
    /// consecutive zero-room pushes. Every one was accepted, indexed and served
    /// as "this model has no rooms"; the only signal anything was wrong was a
    /// person noticing the drawing was blank.
    ///
    /// Both ingest paths are covered, because they count rooms in different
    /// places — the buffered one off the deserialized payload, the streaming one
    /// as it reads lines — and a guard on only one of them is a guard with a
    /// documented way around it.
    #[tokio::test]
    async fn test_rooms_push_with_no_rooms_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let upload = rooms_upload("m1", "2026-01-01T00:00:00Z", Some("New Construction"), vec![]);

        let (status, message) = ingest_rooms(State(state.clone()), Json(upload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("contains no rooms"), "{message}");
        // Names the phase, because a filter that matched nothing is what this
        // nearly always is, and "0 rooms" alone sends people to the server.
        assert!(message.contains("New Construction"), "message names the phase: {message}");
        // Nothing was stored: a refused push must not leave a lineage behind.
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert!(state.list_snapshot_ids(&key).unwrap().is_empty(), "nothing stored");
    }

    /// The streaming path counts rooms separately, so it gets the guard
    /// separately. Envelope line, then no room lines at all.
    #[tokio::test]
    async fn test_streamed_rooms_push_with_no_rooms_is_refused() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let envelope = serde_json::json!({
            "schema_version": SUPPORTED_SCHEMA,
            "project": { "id": "p1", "name": "P" },
            "snapshot": { "taken_at": "2026-01-01T00:00:00Z" },
            "phase": "New Construction",
            "models": [{ "id": "m1", "name": "M", "source": "revit", "levels": [] }],
        });
        let body = Body::from(format!(
            "{envelope}
"
        ));

        let (status, message) = ingest_rooms_stream(State(state), body).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("contains no rooms"), "{message}");
    }

    /// **A doors push against an EMPTY rooms snapshot is accepted**, and is
    /// reported rather than refused.
    ///
    /// This is where the 2026-08-03 regression used to be caught: the gate
    /// asked whether a rooms snapshot *file* existed, which an empty one does,
    /// so 26 doors referencing 22 room ids were stored against zero rooms. The
    /// gate that fixed it is gone — ingest no longer requires rooms at all —
    /// and the regression is guarded from both ends instead: `reject_empty_rooms`
    /// stops the empty snapshot being *written*, and `opening_report` reports every
    /// unresolvable reference on every read rather than once, at the push.
    ///
    /// What this asserts is that the doors still land, because that is what
    /// makes them visible to the report that now owns the question.
    #[tokio::test]
    async fn test_doors_push_against_an_empty_rooms_snapshot_is_stored() {
        let state: Shared = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };

        // Write an empty rooms snapshot directly, as the five real ones were —
        // ingest would now refuse it, and that is the point of going round it.
        let empty = RoomPayload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".to_string(), name: "P".to_string() },
            model: Model { id: "m1".to_string(), name: "M".to_string(), source: "revit".to_string() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".to_string() },
            phase: Some("New Construction".to_string()),
            model_to_shared: None,
            room_boundary: None,
            levels: vec![],
            rooms: vec![],
        };
        state.set_snapshot(empty).unwrap();
        assert!(!state.list_snapshot_ids(&key).unwrap().is_empty(), "a snapshot file exists");

        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));
        let (status, _) = ingest_doors(State(state.clone()), Json(payload)).await.expect("stored, not refused");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            state
                .all_opening_snapshots::<crate::contract::DoorPayload>(crate::storage::SnapshotKind::Doors, None)
                .unwrap()
                .len(),
            1,
            "the doors are on disk for QA to report on"
        );
    }

    /// **Doors may be pushed before their rooms**, which is the whole point of
    /// removing the rooms-first gate.
    ///
    /// The gate used to refuse this, on the reasoning that a door's
    /// `from_room`/`to_room` have nothing to resolve against. That reasoning
    /// only held while the export's ids were the sole answer to "which room";
    /// with the server resolving a door's rooms from its own position, "not yet"
    /// is a legitimate state, and refusing meant refusing data that becomes
    /// resolvable the moment the rooms arrive.
    #[tokio::test]
    async fn test_doors_push_to_a_model_without_rooms_is_accepted() {
        let state = std::sync::Arc::new(AppState::new(Box::new(MemStore::new()), single_project("p1"), None));
        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));

        let (status, Json(body)) = ingest_doors(State(state.clone() as Shared), Json(payload))
            .await
            .expect("doors may arrive first");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.door_count, 1);
        assert_eq!(
            state
                .all_opening_snapshots::<crate::contract::DoorPayload>(crate::storage::SnapshotKind::Doors, None)
                .unwrap()
                .len(),
            1
        );
        // And it phased the lineage, exactly as a first rooms push would have.
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));
    }

    /// **Doors diverge from rooms here.** A rooms push whose phase disagrees is
    /// quarantined and promotable; a doors push is refused, because promoting it
    /// would re-phase the lineage while the rooms stayed behind, leaving these
    /// doors pointing at another phase's rooms.
    #[tokio::test]
    async fn test_doors_push_with_a_disagreeing_phase_is_refused_not_quarantined() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("Existing"));

        let (status, message) = ingest_doors(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("Existing") && message.contains("New Construction"), "{message}");
        assert!(state
            .all_opening_snapshots::<crate::contract::DoorPayload>(crate::storage::SnapshotKind::Doors, None)
            .unwrap()
            .is_empty());
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert!(state.pending_snapshot(&key).unwrap().is_none(), "never quarantined");
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"), "lineage unmoved");
    }

    /// Phase folding is the contract's, not a second implementation: a doors
    /// push differing only in case and surrounding whitespace agrees.
    #[tokio::test]
    async fn test_doors_phase_comparison_folds_case_and_whitespace() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("  new CONSTRUCTION "));

        let (status, _) = ingest_doors(State(state.clone()), Json(payload)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
    }

    /// A doors push carrying no phase is refused, exactly as a rooms one is:
    /// unfiltered doors are a mix of every phase and there is no safe default.
    #[tokio::test]
    async fn test_doors_push_without_a_phase_is_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", None);

        let (status, message) = ingest_doors(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("carries no phase"), "{message}");
    }

    /// An **unphased** lineage — a model whose rooms were pushed before phasing
    /// existed — accepts a doors push and is phased by it, exactly as a first
    /// phased rooms push would phase it. This is the live case for the House A
    /// sample, whose stored rooms snapshot carries no phase.
    #[tokio::test]
    async fn test_doors_push_phases_an_unphased_lineage() {
        let state = state_with_rooms(None).await;
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert_eq!(state.model_phase(&key).unwrap(), None);

        let payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));
        let (status, _) = ingest_doors(State(state.clone()), Json(payload)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));

        // The rooms snapshot still reports itself unphased — it was, and a later
        // doors push does not retroactively relabel what was stored.
        let stored = state.all_snapshots(None).unwrap();
        assert_eq!(stored[0].1.phase, None);
    }

    /// Doors version independently of rooms: a payload stamped with the *room*
    /// schema is refused, and the message names the doors schema so a producer
    /// is told which number it should be sending.
    #[tokio::test]
    async fn test_doors_push_with_the_room_schema_version_is_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let mut payload = door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));
        payload.schema_version = SUPPORTED_SCHEMA;

        let (status, message) = ingest_doors(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains(&format!("this server speaks {SUPPORTED_DOOR_SCHEMA}")), "{message}");
    }

    /// A blank `taken_at` is minted server-side and reported, the same
    /// `ensure_taken_at` contract rooms have — not a second implementation.
    #[tokio::test]
    async fn test_doors_push_mints_a_blank_snapshot_id() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("p1", "m1", "", Some("New Construction"));

        let (_, body) = ingest_doors(State(state.clone()), Json(payload)).await.expect("accepted");
        assert!(body.snapshot_id_generated);
        assert!(crate::contract::validate_snapshot_id(&body.snapshot_taken_at).is_ok());
    }

    /// The buffered and streamed doors routes must store identical results —
    /// which route a producer picked cannot change what is stored, the same
    /// lockstep rule the rooms pair has.
    #[tokio::test]
    async fn test_doors_stream_matches_the_buffered_path() {
        let state = state_with_rooms(Some("New Construction")).await;

        let body = concat!(
            r#"{"schema_version":2,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-02-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"d1","level_id":"1","loops":[],"from_room":"r1","type_id":"t1","type_name":"Single"}"#,
            "\n",
            "\n", // a trailing blank line is tolerated, as on the rooms stream
        );
        let (status, streamed) = ingest_doors_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(streamed.door_count, 1);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored = state.get_door_snapshot(&key, "2026-02-01T00:00:00Z").unwrap().expect("stored");
        let door = &stored.doors[0];
        assert_eq!(door.id, "d1");
        assert_eq!(door.from_room.as_deref(), Some("r1"));
        assert_eq!(door.to_room, None, "an external door streams as None, not an error");
    }

    /// The stream route refuses on the envelope line alone, before reading any
    /// door lines — a push that will be refused should cost the producer one
    /// line, not the whole body. The malformed line below is never parsed, and
    /// that is the assertion: the error is the envelope's, not the parser's.
    ///
    /// The refusal under test is the **phase** one. It used to be the rooms
    /// gate, which no longer exists — see `check_doors_ingest`.
    #[tokio::test]
    async fn test_doors_stream_refuses_from_the_envelope_alone() {
        let state = state_with_rooms(Some("New Construction")).await;
        let body = concat!(
            r#"{"schema_version":2,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-02-01T00:00:00Z"},"phase":"Existing","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"this is not a door and is never parsed"#, // malformed on purpose
        );

        let (status, message) = ingest_doors_stream(State(state.clone()), Body::from(body)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "the gate ran, not the line parser");
        assert!(message.contains("Existing") && message.contains("New Construction"), "{message}");
    }

    /// An unregistered project is refused for doors exactly as for rooms — a
    /// project must be onboarded before it can push anything.
    #[tokio::test]
    async fn test_doors_push_to_an_unregistered_project_is_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = door_payload("nope", "m1", "2026-02-01T00:00:00Z", Some("New Construction"));

        let (status, message) = ingest_doors(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("no settings configured"), "{message}");
    }

    // ---------- windows ingest ----------
    //
    // Deliberately NOT a copy of the doors set above. The sinks, the commit and
    // the phase gate are the same functions those tests already exercise; what
    // is untested until here is the *pairing* -- that the windows routes hand
    // those functions `SnapshotKind::Windows`, the windows schema and the
    // windows label, and that nothing crosses over into the doors slot. Every
    // test below fails if one of those four is wired wrong, and none of them
    // re-asserts behaviour that is not per entity.

    /// One model's windows as a v1 upload.
    ///
    /// Builds its elements with `make_door`, which is not sloppiness: the record
    /// IS shared (`contract::Opening`), so a second builder would only assert
    /// that two identical struct literals are identical. The envelope is what
    /// differs, and that is what this helper carries.
    fn window_payload(project: &str, model: &str, ts: &str, phase: Option<&str>) -> crate::contract::WindowsUpload {
        crate::contract::WindowsUpload {
            schema_version: crate::contract::SUPPORTED_WINDOW_SCHEMA,
            project: Project { id: project.to_string(), name: "P".to_string() },
            snapshot: Snapshot { taken_at: ts.to_string() },
            phase: phase.map(str::to_string),
            models: vec![crate::contract::windows::WindowModelUpload {
                envelope: crate::contract::WindowModelEnvelope {
                    model: Model { id: model.to_string(), name: "M".to_string(), source: "revit".to_string() },
                    model_to_shared: None,
                    levels: vec![],
                },
                windows: vec![make_door("w1", Some("r1"), None)],
            }],
        }
    }

    /// **Three kinds, three slots, one model.** The property R1 rests on, now
    /// asserted for the kind that arrived last: a windows push must land in its
    /// own storage slot and leave the rooms and doors lineages exactly as they
    /// were.
    ///
    /// This is the test that would have caught a `SnapshotKind` threaded wrong.
    /// A windows route that passed `Doors` anywhere -- to the sinks, to the
    /// manifest, to the read -- compiles perfectly and would overwrite the
    /// doors snapshot with windows.
    #[tokio::test]
    async fn test_windows_land_in_their_own_slot_beside_rooms_and_doors() {
        let state = state_with_rooms(Some("New Construction")).await;
        let _ = ingest_doors(
            State(state.clone()),
            Json(door_payload("p1", "m1", "2026-02-01T00:00:00Z", Some("New Construction"))),
        )
        .await
        .expect("doors accepted");

        let (status, body) = ingest_windows(
            State(state.clone()),
            Json(window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("New Construction"))),
        )
        .await
        .expect("windows accepted");
        assert_eq!(status, StatusCode::OK);
        assert!(body.accepted);
        assert_eq!(body.window_count, 1);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let windows = state
            .all_opening_snapshots::<crate::contract::WindowPayload>(crate::storage::SnapshotKind::Windows, None)
            .unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].1.windows[0].id, "w1");

        // The other two lineages are untouched -- same ids, same counts.
        assert_eq!(state.list_snapshot_ids(&key).unwrap(), vec!["2026-01-01T00:00:00Z".to_string()]);
        assert_eq!(state.list_door_snapshot_ids(&key).unwrap(), vec!["2026-02-01T00:00:00Z".to_string()]);
        let doors = state
            .all_opening_snapshots::<crate::contract::DoorPayload>(crate::storage::SnapshotKind::Doors, None)
            .unwrap();
        assert_eq!(doors.len(), 1);
        assert_eq!(doors[0].1.doors[0].id, "d1", "the doors snapshot is still doors");
    }

    /// The phase gate applies to windows on the doors terms: refused, never
    /// quarantined. Same reasoning -- activating it would re-phase the lineage
    /// while the rooms stayed behind.
    #[tokio::test]
    async fn test_windows_push_with_a_disagreeing_phase_is_refused_not_quarantined() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("Existing"));

        let (status, message) = ingest_windows(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("Existing") && message.contains("New Construction"), "{message}");
        assert!(state
            .all_opening_snapshots::<crate::contract::WindowPayload>(crate::storage::SnapshotKind::Windows, None)
            .unwrap()
            .is_empty());
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert!(state.pending_snapshot(&key).unwrap().is_none(), "never quarantined");
        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"), "lineage unmoved");
    }

    /// **The refusal has to say "windows".**
    ///
    /// The message is now built from `kind.label()` rather than written out per
    /// entity, which is the right shape and also a new way to be wrong: a
    /// windows route that passed `SnapshotKind::Doors` to the gate would refuse
    /// correctly and tell the operator to go and look at their doors. That is a
    /// worse failure than no message, so the noun is asserted rather than
    /// assumed.
    #[tokio::test]
    async fn test_a_windows_refusal_names_windows_not_doors() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = window_payload("p1", "m1", "2026-03-01T00:00:00Z", None);

        let (status, message) = ingest_windows(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("windows"), "names the entity that was pushed: {message}");
        assert!(!message.contains("doors"), "and never the other one: {message}");
    }

    /// **The doors schema version is refused on the windows route**, which is
    /// the version lines being independent made real.
    ///
    /// Windows are v1 and doors are v2, so a producer that copied its doors
    /// push and changed the URL sends a plausible-looking 2 here. Accepting it
    /// would store a payload under a contract it does not satisfy; the refusal
    /// names the number this route wants.
    #[tokio::test]
    async fn test_windows_push_with_the_doors_schema_version_is_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let mut payload = window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("New Construction"));
        payload.schema_version = crate::contract::SUPPORTED_DOOR_SCHEMA;

        let (status, message) = ingest_windows(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            message.contains(&crate::contract::SUPPORTED_WINDOW_SCHEMA.to_string()),
            "names the version this route accepts: {message}"
        );
    }

    /// A windows push phases an unphased lineage, exactly as a rooms or doors
    /// push does. Now that three entities can be the first to arrive, whichever
    /// gets there first sets the phase.
    #[tokio::test]
    async fn test_windows_push_phases_an_unphased_lineage() {
        let state = state_with_rooms(None).await;
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert!(state.model_phase(&key).unwrap().is_none(), "unphased to begin with");

        let payload = window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("New Construction"));
        let _ = ingest_windows(State(state.clone()), Json(payload)).await.expect("accepted");

        assert_eq!(state.model_phase(&key).unwrap().as_deref(), Some("New Construction"));
    }

    /// **An empty windows list is accepted**, which is where windows part
    /// company with rooms and side with doors.
    ///
    /// A rooms push with no rooms is a producer fault -- nobody exports a
    /// document with no rooms. A model with rooms and no windows is a service
    /// core or an internal floor, and the server cannot tell that from a broken
    /// export. The producer refuses a windowless *run*, because only it knows
    /// how many the export held.
    #[tokio::test]
    async fn test_a_windows_push_with_no_windows_is_accepted() {
        let state = state_with_rooms(Some("New Construction")).await;
        let mut payload = window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("New Construction"));
        payload.models[0].windows.clear();

        let (status, body) = ingest_windows(State(state.clone()), Json(payload)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.window_count, 0);
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert_eq!(
            state
                .list_opening_snapshot_ids(crate::storage::SnapshotKind::Windows, &key)
                .unwrap()
                .len(),
            1,
            "the empty snapshot is stored, not silently dropped"
        );
    }

    /// The buffered and streamed windows routes must store identical results --
    /// which route a producer picked cannot change what is stored.
    #[tokio::test]
    async fn test_windows_stream_matches_the_buffered_path() {
        let state = state_with_rooms(Some("New Construction")).await;

        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"w1","level_id":"1","loops":[],"from_room":"r1","type_id":"t1","type_name":"Awning"}"#,
            "\n",
            "\n", // a trailing blank line is tolerated, as on the other streams
        );
        let (status, streamed) = ingest_windows_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(streamed.window_count, 1);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored: crate::contract::WindowPayload = state
            .get_opening_snapshot(crate::storage::SnapshotKind::Windows, &key, "2026-03-01T00:00:00Z")
            .unwrap()
            .expect("stored");
        let window = &stored.windows[0];
        assert_eq!(window.id, "w1");
        assert_eq!(window.from_room.as_deref(), Some("r1"));
        assert_eq!(window.to_room, None, "an external window streams as None, not an error");
    }

    /// The buffered and streamed FF&E routes must store identical results --
    /// which route a producer picked cannot change what is stored. Load-bearing
    /// for this entity in a way it is not for openings: an FF&E push is
    /// hundreds of elements, so the stream is the one a real producer uses and
    /// the buffered path is the one the fixtures use.
    #[tokio::test]
    async fn test_ffe_stream_matches_the_buffered_path() {
        let state = state_with_rooms(Some("New Construction")).await;

        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"f1","level_id":"1","category":"OST_Furniture","room":"r1","#,
            r#""type_id":"t1","type_name":"Desk 1600x800"}"#,
            "\n",
            "\n", // a trailing blank line is tolerated, as on the other streams
        );
        let (status, streamed) = ingest_ffe_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(streamed.ffe_count, 1);

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored: crate::contract::FfePayload = state
            .get_opening_snapshot(crate::storage::SnapshotKind::Ffe, &key, "2026-03-01T00:00:00Z")
            .unwrap()
            .expect("stored");
        let item = &stored.ffe[0];
        assert_eq!(item.id, "f1");
        assert_eq!(item.category, "OST_Furniture");
        assert_eq!(item.room.as_deref(), Some("r1"));
        assert!(item.loops.is_empty(), "no footprint reaches the wire until upstream change U1");
    }

    /// **A component is stored, not filtered**, which is the whole reason
    /// `[ffe] nested_components` can be a read-time policy at all. The doors
    /// path drops a leaf at the producer and nothing downstream can see or
    /// change that; here the item lands, is counted, and the read decides.
    #[tokio::test]
    async fn test_a_component_is_stored_rather_than_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"model_id":"m1","id":"f2","level_id":"1","category":"OST_Furniture","room":"r1","#,
            r#""super_component_id":"3729614","type_id":"t","type_name":"Handle_Joinery_FIJO_900"}"#,
            "\n",
        );
        let (status, streamed) = ingest_ffe_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(streamed.ffe_count, 1, "the push counts what it stored, components included");

        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let stored: crate::contract::FfePayload = state
            .get_opening_snapshot(crate::storage::SnapshotKind::Ffe, &key, "2026-03-01T00:00:00Z")
            .unwrap()
            .expect("stored");
        assert_eq!(stored.ffe[0].super_component_id.as_deref(), Some("3729614"));
    }

    /// An empty FF&E push is accepted and stored, exactly as an empty doors or
    /// windows push is. A model with rooms and no furniture is ordinary -- a
    /// shell, a base-build package -- and the server cannot tell that from a
    /// broken export. The producer refuses an empty run; the server does not.
    #[tokio::test]
    async fn test_an_ffe_push_with_no_items_is_accepted() {
        let state = state_with_rooms(Some("New Construction")).await;
        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"New Construction","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
        );
        let (status, body) = ingest_ffe_stream(State(state.clone()), Body::from(body)).await.expect("accepted");
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.ffe_count, 0);
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        assert_eq!(
            state.list_opening_snapshot_ids(crate::storage::SnapshotKind::Ffe, &key).unwrap().len(),
            1,
            "the empty snapshot is stored, not silently dropped"
        );
    }

    /// **An FF&E push that disagrees on phase is refused, never quarantined** --
    /// the doors rule, reached through the same gate. Promoting it would move
    /// the lineage while every room snapshot stayed behind, stranding the rooms
    /// `Item::room` resolves against. The refusal comes off the envelope line
    /// alone, so a doomed push costs the producer one line rather than a body
    /// of several hundred items.
    #[tokio::test]
    async fn test_ffe_stream_refuses_a_disagreeing_phase_from_the_envelope_alone() {
        let state = state_with_rooms(Some("New Construction")).await;
        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"Existing","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"this is not an item and is never parsed"#, // malformed on purpose
        );

        let (status, message) = ingest_ffe_stream(State(state.clone()), Body::from(body)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "the gate ran, not the line parser");
        assert!(message.contains("Existing") && message.contains("New Construction"), "{message}");
    }

    /// The windows stream refuses on the envelope line alone, before reading
    /// any window line -- a push that will be refused should cost the producer
    /// one line, not the whole body. The malformed line below is never parsed,
    /// and that is the assertion.
    #[tokio::test]
    async fn test_windows_stream_refuses_from_the_envelope_alone() {
        let state = state_with_rooms(Some("New Construction")).await;
        let body = concat!(
            r#"{"schema_version":1,"project":{"id":"p1","name":"P"},"#,
            r#""snapshot":{"taken_at":"2026-03-01T00:00:00Z"},"phase":"Existing","#,
            r#""models":[{"id":"m1","name":"M","source":"revit"}]}"#,
            "\n",
            r#"{"this is not a window and is never parsed"#, // malformed on purpose
        );

        let (status, message) = ingest_windows_stream(State(state.clone()), Body::from(body)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "the gate ran, not the line parser");
        assert!(message.contains("Existing") && message.contains("New Construction"), "{message}");
    }

    /// An unregistered project is refused for windows exactly as for the other
    /// two -- a project must be onboarded before it can push anything.
    #[tokio::test]
    async fn test_windows_push_to_an_unregistered_project_is_refused() {
        let state = state_with_rooms(Some("New Construction")).await;
        let payload = window_payload("nope", "m1", "2026-03-01T00:00:00Z", Some("New Construction"));

        let (status, message) = ingest_windows(State(state.clone()), Json(payload)).await.unwrap_err();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(message.contains("no settings configured"), "{message}");
    }

    /// **The windows read answers under its own two keys.**
    ///
    /// `schema_version` is 1 where doors are 2, and the element list is
    /// `windows` where theirs is `doors`. Those are the only two things
    /// `WindowsResult` exists for, so they are what this asserts.
    ///
    /// **It drives `get_windows` and reads the response BODY, deliberately.**
    /// The first version of this test called `assemble_openings` and wrapped it
    /// in `WindowsResult` itself -- which asserted that the result type has the
    /// right keys, a thing the struct definition already says, and proved
    /// nothing about the handler. Mutating `get_windows` to wrap the assembly in
    /// `DoorsResult` left it passing. A test whose doc comment claims to catch
    /// something it cannot is worse than no test, so it goes through the route.
    #[tokio::test]
    async fn test_the_windows_read_uses_the_windows_keys() {
        let state = state_with_rooms(Some("New Construction")).await;
        let _ = ingest_windows(
            State(state.clone()),
            Json(window_payload("p1", "m1", "2026-03-01T00:00:00Z", Some("New Construction"))),
        )
        .await
        .expect("accepted");

        let query = DoorsQuery {
            project: Some("p1".to_string()),
            building: None,
            milestone: None,
            filter: None,
            storey_elevations: None,
            storey_level_ids: None,
        };
        let response = get_windows(State(state), HeaderMap::new(), Query(query)).await.expect("read");
        assert_eq!(response.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("body");
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("json");

        assert_eq!(json["schema_version"], 1, "windows are v1, doors are v2");
        assert!(json.get("windows").is_some(), "the element list is named windows");
        assert!(json.get("doors").is_none(), "and never doors");
        assert_eq!(json["windows"].as_array().unwrap().len(), 1);
    }
    // ---------- level-scoped pushes (`scoped_push`) ----------

    /// The stream routes behind the scope middleware, as `build_router` wires them.
    fn scoped_router(state: &Shared) -> axum::Router {
        use axum::routing::post;
        axum::Router::new()
            .route("/rooms/stream", post(ingest_rooms_stream))
            .route("/doors/stream", post(ingest_doors_stream))
            .route("/floors/stream", post(ingest_floors_stream))
            .route("/ffe/stream", post(ingest_ffe_stream))
            .route_layer(axum::middleware::from_fn_with_state(state.clone(), crate::scoped_push::scope_stream))
            .with_state(state.clone())
    }

    async fn send(state: &Shared, path: &str, body: String) -> (StatusCode, String) {
        use tower::ServiceExt;
        let response = scoped_router(state)
            .oneshot(axum::http::Request::builder().method("POST").uri(path).body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    fn stream_body(schema: u32, taken_at: &str, model_extra: &str, lines: &[&str]) -> String {
        let mut out = format!(
            r#"{{"schema_version":{schema},"project":{{"id":"p1","name":"P"}},"snapshot":{{"taken_at":"{taken_at}"}},"phase":"New Construction","models":[{{"id":"m1","name":"M","source":"revit",{model_extra}"levels":[{{"id":"L1","name":"Level 1","elevation":0.0}},{{"id":"L2","name":"Level 2","elevation":3000.0}}]}}]}}"#
        );
        out.push('\n');
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    fn room_ids(state: &Shared) -> Vec<(String, String)> {
        let stored = state.all_snapshots(None).unwrap();
        let mut rooms: Vec<(String, String)> =
            stored[0].1.rooms.iter().map(|r| (r.id.clone(), r.level_id.clone())).collect();
        rooms.sort();
        rooms
    }

    #[tokio::test]
    async fn test_a_scoped_rooms_push_replaces_its_levels_and_keeps_the_rest() {
        let state = phase_state();
        let room = |id: &str, level: &str| {
            format!(r#"{{"model_id":"m1","id":"{id}","name":"Room {id}","level_id":"{level}","loops":[]}}"#)
        };
        let (status, _) = send(
            &state,
            "/rooms/stream",
            stream_body(7, "2026-01-01T00:00:00Z", "", &[&room("a", "L1"), &room("b", "L1"), &room("c", "L2")]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Level 1 again: `a` stays, `b` is gone (deleted in Revit), `d` is new. Level 2 is not sent.
        let scoped = stream_body(
            7,
            "2026-01-02T00:00:00Z",
            r#""scope":{"levels":["L1"]},"#,
            &[&room("a", "L1"), &room("d", "L1")],
        );
        let (status, body) = send(&state, "/rooms/stream", scoped).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            room_ids(&state),
            vec![
                ("a".into(), "L1".into()),
                ("c".into(), "L2".into()),
                ("d".into(), "L1".into())
            ],
            "b was on a replaced level and is gone; c, on another, was carried over whole"
        );
    }

    #[tokio::test]
    async fn test_a_scoped_push_that_empties_its_level_is_not_an_empty_push() {
        let state = phase_state();
        let room = |id: &str, level: &str| {
            format!(r#"{{"model_id":"m1","id":"{id}","name":"Room {id}","level_id":"{level}","loops":[]}}"#)
        };
        send(
            &state,
            "/rooms/stream",
            stream_body(7, "2026-01-01T00:00:00Z", "", &[&room("a", "L1"), &room("c", "L2")]),
        )
        .await;
        let scoped = stream_body(7, "2026-01-02T00:00:00Z", r#""scope":{"levels":["L1"]},"#, &[]);
        let (status, body) = send(&state, "/rooms/stream", scoped).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(room_ids(&state), vec![("c".into(), "L2".into())]);
    }

    #[tokio::test]
    async fn test_an_element_outside_the_scope_refuses_the_push_and_stores_nothing() {
        let state = phase_state();
        let room = |id: &str, level: &str| {
            format!(r#"{{"model_id":"m1","id":"{id}","name":"Room {id}","level_id":"{level}","loops":[]}}"#)
        };
        send(
            &state,
            "/rooms/stream",
            stream_body(7, "2026-01-01T00:00:00Z", "", &[&room("a", "L1"), &room("c", "L2")]),
        )
        .await;
        let scoped = stream_body(7, "2026-01-02T00:00:00Z", r#""scope":{"levels":["L1"]},"#, &[&room("c", "L2")]);
        let (status, body) = send(&state, "/rooms/stream", scoped).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body.contains("not in the push's scope"), "{body}");
        assert_eq!(
            state
                .list_snapshot_ids(&ModelKey { project_id: "p1".into(), model_id: "m1".into() })
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn test_a_scoped_first_push_is_just_what_it_sent() {
        let state = phase_state();
        let scoped = stream_body(
            7,
            "2026-01-01T00:00:00Z",
            r#""scope":{"levels":["L1"]},"#,
            &[r#"{"model_id":"m1","id":"a","name":"A","level_id":"L1","loops":[]}"#],
        );
        let (status, body) = send(&state, "/rooms/stream", scoped).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(room_ids(&state), vec![("a".into(), "L1".into())]);
    }

    #[tokio::test]
    async fn test_a_malformed_scope_is_refused_before_anything_is_read() {
        let state = phase_state();
        let scoped = stream_body(7, "2026-01-01T00:00:00Z", r#""scope":{"levels":[]},"#, &[]);
        let (status, body) = send(&state, "/rooms/stream", scoped).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    /// The generic path: a surface entity (floors) and an item entity (FF&E) behave the same, and
    /// carried-over elements keep their properties through the decode and re-encode.
    #[tokio::test]
    async fn test_scoped_floors_and_ffe_carry_the_other_levels_over_intact() {
        let state = phase_state();
        let floor = |id: &str, level: &str| {
            format!(
                r#"{{"model_id":"m1","id":"{id}","level_id":"{level}","height_offset":0.0,"polygons":[{{"loops":[{{"points":[{{"x":0,"y":0}},{{"x":10,"y":0}},{{"x":10,"y":10}}]}}]}}]}}"#
            )
        };
        send(
            &state,
            "/floors/stream",
            stream_body(1, "2026-01-01T00:00:00Z", "", &[&floor("f1", "L1"), &floor("f2", "L2")]),
        )
        .await;
        let (status, body) = send(
            &state,
            "/floors/stream",
            stream_body(1, "2026-01-02T00:00:00Z", r#""scope":{"levels":["L2"]},"#, &[&floor("f3", "L2")]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let key = ModelKey { project_id: "p1".into(), model_id: "m1".into() };
        let latest: crate::contract::FloorPayload = state
            .get_opening_snapshot(SnapshotKind::Floors, &key, "2026-01-02T00:00:00Z")
            .unwrap()
            .expect("the scoped push is its own snapshot");
        let mut ids: Vec<&str> = latest.floors.iter().map(|f| f.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec!["f1", "f3"]);
        assert_eq!(latest.floors.iter().find(|f| f.id == "f1").unwrap().polygons[0].loops[0].points.len(), 3);

        let item = |id: &str, level: &str, mark: &str| {
            format!(
                r#"{{"model_id":"m1","id":"{id}","level_id":"{level}","category":"OST_Furniture","type_id":"t","type_name":"Chair","properties":{{"Mark":{{"storage_type":"String","value":"{mark}"}}}}}}"#
            )
        };
        send(
            &state,
            "/ffe/stream",
            stream_body(1, "2026-01-01T00:00:00Z", "", &[&item("i1", "L1", "M1"), &item("i2", "L2", "M2")]),
        )
        .await;
        let (status, body) = send(
            &state,
            "/ffe/stream",
            stream_body(1, "2026-01-02T00:00:00Z", r#""scope":{"levels":["L1"]},"#, &[&item("i3", "L1", "M3")]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let latest: crate::contract::FfePayload = state
            .get_opening_snapshot(SnapshotKind::Ffe, &key, "2026-01-02T00:00:00Z")
            .unwrap()
            .expect("stored");
        let mut ids: Vec<&str> = latest.ffe.iter().map(|i| i.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec!["i2", "i3"]);
        let carried = latest.ffe.iter().find(|i| i.id == "i2").unwrap();
        assert_eq!(
            carried.properties.get("Mark").map(|p| p.value.as_str()),
            Some("M2"),
            "properties survive the carry"
        );
    }
}
