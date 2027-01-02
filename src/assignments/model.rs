//! What an assignment holds: the room, the mapping or box a person settled on, their own changes and
//! additions, and the request and list-row shapes around it.

use serde::{Deserialize, Serialize};

/// The room, qualified by its model because a room id is unique only within one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomKey {
    pub model_id: String,
    pub room_id: String,
}

/// A box a person laid over a room by hand: the blueprint's own outline, moved, turned and
/// stretched until it matches a room whose outline is not quite the blueprint's. **The box is the
/// room reference the recipes are resolved against** (plan decision 6): items keep their size, a
/// fixed distance keeps its millimetres, a percentage stretches with the box. The room's own outline
/// is then only what findings are judged against.
///
/// `world = centre + R(rotate_deg) * S(sx, sy) * (p - c0)`, where `c0` is the vertex mean of the
/// blueprint's coarse outline (the pivot, so a stretch and a turn do not move the box), `S` stretches
/// along the BLUEPRINT's own axes (so they follow the box round when it is turned), and
/// `centre = room vertex mean + (dx_mm, dy_mm)`. Held relative to the room, so a room that moves is
/// followed. No mirroring: both scales are positive (decision 7).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub dx_mm: f64,
    pub dy_mm: f64,
    /// Counter-clockwise, degrees.
    pub rotate_deg: f64,
    pub sx: f64,
    pub sy: f64,
}

/// A stretch outside this is a different room, not a stretch.
pub const MIN_SCALE: f64 = 0.2;

pub const MAX_SCALE: f64 = 5.0;

pub(super) const MAX_FRAME_MOVE_MM: f64 = 200_000.0;

impl Frame {
    /// The box as it is kept: finite, in range, the turn in (-180, 180].
    pub fn checked(self) -> Result<Frame, String> {
        let all = [self.dx_mm, self.dy_mm, self.rotate_deg, self.sx, self.sy];
        if all.iter().any(|v| !v.is_finite()) {
            return Err("a box has finite numbers".to_string());
        }
        if self.dx_mm.abs() > MAX_FRAME_MOVE_MM || self.dy_mm.abs() > MAX_FRAME_MOVE_MM {
            return Err(format!("a box sits within {MAX_FRAME_MOVE_MM} mm of its room"));
        }
        if !(MIN_SCALE..=MAX_SCALE).contains(&self.sx) || !(MIN_SCALE..=MAX_SCALE).contains(&self.sy) {
            return Err(format!(
                "a box stretches between {MIN_SCALE} and {MAX_SCALE} times; that is a different room"
            ));
        }
        let mut r = self.rotate_deg % 360.0;
        if r > 180.0 {
            r -= 360.0;
        } else if r <= -180.0 {
            r += 360.0;
        }
        Ok(Frame { rotate_deg: r, ..self })
    }

    /// Where blueprint point `p` lands: `c0` is the blueprint outline's pivot and `centre` where the
    /// pivot goes.
    pub fn place(&self, p: (f64, f64), c0: (f64, f64), centre: (f64, f64)) -> (f64, f64) {
        let (x, y) = ((p.0 - c0.0) * self.sx, (p.1 - c0.1) * self.sy);
        let (s, c) = self.rotate_deg.to_radians().sin_cos();
        (centre.0 + x * c - y * s, centre.1 + x * s + y * c)
    }
}

/// How the blueprint's edges were put on the room's. At most one of the three is set; none
/// means "the best fit by shape and doors, worked out on every read".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    /// A box laid over the room by hand (see `Frame`); the blueprint's edges map to the box's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    /// Blueprint edge `i` to room edge `(i + shift) % edges`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<usize>,
    /// The room edge for each blueprint edge, chosen by a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_map: Option<Vec<usize>>,
}

/// A person's change to ONE blueprint item in ONE room, kept with the assignment: leave it out, or
/// move and turn it from where the resolver put it.
///
/// **Applied to the resolver's answer, never to the blueprint**, so the blueprint stays the intent
/// and the change is this room's alone. **Whole millimetres and degrees**, which is what a person
/// types and what lets an assignment stay `Eq`. **One per item** (a second would have to be argued
/// with), and an item that is not in the pinned revision is reported by the resolver, not refused
/// here: authored data outlives what it names. **Affects its own item only**: a follower keeps the
/// place the resolver gave it, and can be overridden itself.
///
/// **A nudge has two spellings, and the item-frame one is the one to write.** `along_mm` and `off_mm` are in the
/// item's own frame: along the edge it sits against and into the room from it, so "away from the wall" stays
/// "away from the wall" when the room is turned or the mapping changes. `dx_mm` and `dy_mm` are in the project's
/// plan frame (where the placement is drawn), which is what a drag on the plan gives and what every override stored
/// before the item frame existed holds; they do NOT follow a rotation, and changing the mapping afterwards can
/// leave one that no longer fits. Both may be set and both apply.
///
/// **`base` is what a nudge or turn was made against**: the hash of the item's placement recipe in the revision
/// the override was saved under (`BlueprintItem::recipe_hash`), stamped by the server on save when absent. When a
/// new revision moves the item the hash differs and the nudge is HELD and reported (`override_stale`) rather than
/// riding silently on a place it was never made for. An exclude does not depend on where the item is, so it applies
/// regardless. An override with no `base` (made before it existed) is not checked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemOverride {
    pub item_id: String,
    /// Do not place this item in this room.
    #[serde(default, skip_serializing_if = "is_false")]
    pub exclude: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dx_mm: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dy_mm: i32,
    /// Along the edge the item sits against, from the edge's start towards its end (item frame).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub along_mm: i32,
    /// Into the room from that edge, along its inward normal (item frame).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub off_mm: i32,
    /// The recipe this was made against; see above. Left out by a client, filled in by the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Counter-clockwise, about the item's own centre.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotate_deg: i32,
}

pub(super) fn is_false(b: &bool) -> bool {
    !*b
}

pub(super) fn is_zero(n: &i32) -> bool {
    *n == 0
}

impl ItemOverride {
    /// Whether it changes anything.
    pub fn is_noop(&self) -> bool {
        !self.exclude
            && self.dx_mm == 0
            && self.dy_mm == 0
            && self.along_mm == 0
            && self.off_mm == 0
            && self.rotate_deg == 0
    }

    /// Whether it moves or turns the item (as opposed to leaving it out), which is what a changed recipe strands.
    pub fn moves(&self) -> bool {
        self.dx_mm != 0 || self.dy_mm != 0 || self.along_mm != 0 || self.off_mm != 0 || self.rotate_deg != 0
    }
}

/// One more item in THIS room only: a clone of a blueprint item at a place the person chose on the room's own edge.
/// The corner-guard case: the blueprint has two, this room has a column corner and needs a third, and everything else
/// is fine.
///
/// **Room-local and never written back to the blueprint**: the blueprint stays the standard and the room owns its
/// exception. **A clone by reference** (`clone_of`), so when the blueprint changes the guard's type the extra guard
/// changes with it; an addition that stood alone would have to be edited in every room. **The recipe is on the ROOM's
/// coarse outline** (`edge` is the room's own edge, not the blueprint's), in fixed millimetres, because a column corner
/// is a jog the coarse outline removed and the person points at the wall that is there. Whole numbers, so an
/// assignment stays `Eq`. `id` begins with `add-`, which an element id (a number) never does, so it cannot collide with
/// a blueprint item; the resolver reports an addition whose item has gone (`addition_unused`), never an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAddition {
    pub id: String,
    /// The blueprint item it is a copy of: its type, size, class and properties.
    pub clone_of: String,
    /// The room's coarse edge it stands against.
    pub edge: usize,
    /// From the edge's start along it (mm).
    pub along_mm: i32,
    /// Into the room from the edge (mm).
    pub off_mm: i32,
    /// From the edge's inward normal, counter-clockwise (degrees).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub facing_deg: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub schema_version: u32,
    pub id: String,
    pub blueprint_id: String,
    /// The revision pinned. New assignments take the blueprint's current one.
    pub revision: u32,
    pub room: RoomKey,
    /// The room's name when it was assigned: for display when the room has since gone.
    pub room_name: String,
    #[serde(default)]
    pub mapping: Mapping,
    /// This room's changes to single items (see `ItemOverride`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<ItemOverride>,
    /// Items this room has that the blueprint does not (see `ItemAddition`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additions: Vec<ItemAddition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub taken_at: String,
}

/// What a person sends: the blueprint, optionally the revision (the current one if left out),
/// the room, and the mapping.
#[derive(Debug, Clone, Deserialize)]
pub struct AssignRequest {
    pub blueprint_id: String,
    #[serde(default)]
    pub revision: Option<u32>,
    pub room: RoomKey,
    #[serde(default)]
    pub room_name: String,
    #[serde(default)]
    pub mapping: Mapping,
    /// `None` keeps the room's existing overrides (a client written before they existed must not
    /// clear them by assigning again); `Some(vec![])` clears them.
    #[serde(default)]
    pub overrides: Option<Vec<ItemOverride>>,
    /// Same rule as `overrides`: `None` keeps the room's, `Some(vec![])` clears them.
    #[serde(default)]
    pub additions: Option<Vec<ItemAddition>>,
    #[serde(default)]
    pub note: Option<String>,
}

/// An assignment and how it stands against its blueprint today.
#[derive(Debug, Clone, Serialize)]
pub struct AssignmentRow {
    #[serde(flatten)]
    pub assignment: Assignment,
    /// Absent when the blueprint has been deleted: a reported state.
    pub blueprint_name: Option<String>,
    pub current_revision: Option<u32>,
    /// The blueprint's current revision is later than the one pinned.
    pub newer_revision: bool,
    pub blueprint_missing: bool,
}
