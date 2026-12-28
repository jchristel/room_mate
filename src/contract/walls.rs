//! The walls contract: one model's walls, each a plan footprint plus the rooms its own boundary
//! segments say it bounds.
//!
//! **The third variant of the `Surface` record, not a third copy.** A wall's footprint arrives as the
//! same list of pieces a slab's does (every bottom face Revit measures; the reader unions them and never
//! takes one), and it has a level, a height offset, a type and the two property tiers. What is a wall's own
//! is the room link, and it is the opposite of a slab's: a Revit room computes its own boundary and NAMES
//! the wall under each stretch of it (`Room.GetBoundarySegments`), so the link is authored by Revit and
//! carried in `Surface::bounds_rooms`. The server never re-derives it from geometry: a wall lies ALONGSIDE
//! a room, so an overlap test would say it bounds nothing.
//!
//! Envelope, route and storage follow floors; only the list key, `walls`, is the wall's own, for the
//! reason `floors.rs` gives (the key is baked into every stored file).

use serde::{Deserialize, Serialize};

use super::surfaces::{Surface, SurfaceEnvelope, SurfaceModelEnvelope, SurfaceStreamEnvelope, SurfaceUploadParts};
use super::{Level, Model, ModelToShared, Project, Snapshot};

/// One timestamped push of one model's walls. Field for field the `FloorPayload` envelope, and every
/// field means what it means there.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallPayload {
    /// Versions independently of every other entity — see `SUPPORTED_WALL_SCHEMA`.
    pub schema_version: u32,

    pub project: Project,
    pub model: Model,
    #[serde(default)]
    pub snapshot: Snapshot,

    /// The Revit phase this push was filtered to: the range test (created at or before, not demolished
    /// before), as for doors, ceilings and floors.
    #[serde(default)]
    pub phase: Option<String>,

    /// Model→shared placement, per push; the footprint is placed into the project frame at read time.
    #[serde(default)]
    pub model_to_shared: Option<ModelToShared>,

    /// This document's levels, on `SpacePayload::levels`' optional terms.
    #[serde(default)]
    pub levels: Vec<Level>,

    /// **An empty list is legal**: a model with rooms and no walls is ordinary (a fit-out package whose
    /// walls live in the base build) and the server cannot tell it from a broken export. The producer
    /// refuses an empty RUN instead.
    pub walls: Vec<Surface>,
}

/// The buffered multi-model walls upload (`POST /walls`).
#[derive(Debug, Clone, Deserialize)]
pub struct WallsUpload {
    pub schema_version: u32,
    pub project: Project,
    #[serde(default)]
    pub snapshot: Snapshot,
    #[serde(default)]
    pub phase: Option<String>,
    pub models: Vec<WallModelUpload>,
}

impl WallsUpload {
    /// This upload as the streamed route would have received it -- see `SurfaceUploadParts`.
    pub fn into_parts(self) -> SurfaceUploadParts {
        let mut models = Vec::with_capacity(self.models.len());
        let mut elements = Vec::with_capacity(self.models.len());
        for m in self.models {
            elements.push((m.envelope.model.id.clone(), m.walls));
            models.push(m.envelope);
        }
        let envelope = SurfaceStreamEnvelope {
            schema_version: self.schema_version,
            project: self.project,
            snapshot: self.snapshot,
            phase: self.phase,
            models,
        };
        (envelope, elements)
    }
}

/// One model's block on a buffered walls upload.
#[derive(Debug, Clone, Deserialize)]
pub struct WallModelUpload {
    #[serde(flatten)]
    pub envelope: SurfaceModelEnvelope,
    pub walls: Vec<Surface>,
}

/// The walls schema this build accepts. **Starts at 1**: a version records a contract's own history, and
/// sharing a record with floors does not give walls floors' history.
pub const SUPPORTED_WALL_SCHEMA: u32 = 1;

impl super::SnapshotEnvelope for WallPayload {
    fn project(&self) -> &Project {
        &self.project
    }
    fn model(&self) -> &Model {
        &self.model
    }
    fn taken_at(&self) -> &str {
        &self.snapshot.taken_at
    }
    fn phase(&self) -> Option<&str> {
        self.phase.as_deref()
    }
    fn model_to_shared(&self) -> Option<&ModelToShared> {
        self.model_to_shared.as_ref()
    }
    fn levels(&self) -> &[Level] {
        &self.levels
    }
}

impl SurfaceEnvelope for WallPayload {
    fn surfaces(&self) -> &[Surface] {
        &self.walls
    }
    fn surfaces_mut(&mut self) -> &mut Vec<Surface> {
        &mut self.walls
    }
    fn from_model_envelope(
        schema_version: u32,
        project: Project,
        snapshot: Snapshot,
        phase: Option<String>,
        envelope: SurfaceModelEnvelope,
    ) -> Self {
        WallPayload {
            schema_version,
            project,
            model: envelope.model,
            snapshot,
            phase,
            model_to_shared: envelope.model_to_shared,
            levels: envelope.levels,
            walls: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire shape end to end, the one key that is this entity's own (`walls`), and the one field
    /// only a wall fills (`bounds_rooms`). A walls file that parsed as floors, or the reverse, would be
    /// read by the wrong assembly with nothing to say so.
    #[test]
    fn test_wall_payload_round_trips_under_its_own_key() {
        let json = serde_json::json!({
            "schema_version": 1,
            "project":  { "id": "House A", "name": "House A" },
            "model":    { "id": "arch", "name": "Arch", "source": "revit" },
            "snapshot": { "taken_at": "2026-12-28T00:00:00Z" },
            "phase": "New Construction",
            "walls": [{
                "id": "w1",
                "level_id": "lvl1",
                "height_offset": 0.0,
                "bounds_rooms": ["r1", "r2"],
                "polygons": [{ "loops": [{ "points": [
                    { "x": 0.0, "y": 0.0 }, { "x": 10.0, "y": 0.0 }, { "x": 10.0, "y": 0.5 }, { "x": 0.0, "y": 0.5 }
                ] }] }]
            }]
        });
        let payload: WallPayload = serde_json::from_value(json).unwrap();
        assert_eq!(payload.surfaces().len(), 1);
        assert_eq!(payload.walls[0].bounds_rooms, ["r1", "r2"]);

        let back = serde_json::to_value(&payload).unwrap();
        assert!(back.get("walls").is_some(), "stored under `walls`");
        assert!(back.get("floors").is_none(), "and under nothing else");
        assert!(
            serde_json::from_value::<super::super::FloorPayload>(back).is_err(),
            "a walls file must not parse as a floors one"
        );
    }

    /// A ceiling or floor line has no `bounds_rooms` and stores none, so every file written before
    /// walls existed reads and rewrites byte for byte.
    #[test]
    fn test_a_slab_carries_no_bounds_rooms_on_the_wire() {
        let slab: Surface = serde_json::from_value(serde_json::json!({
            "id": "f1", "level_id": "lvl1", "polygons": []
        }))
        .unwrap();
        assert!(slab.bounds_rooms.is_empty());
        assert!(serde_json::to_value(&slab).unwrap().get("bounds_rooms").is_none());
    }
}
