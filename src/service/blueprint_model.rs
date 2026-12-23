//! What a blueprint revision holds: the room's outline, and each item as a recipe
//! against the outline's edges.
//!
//! **A recipe, never coordinates.** An item is stored as *which edge, how far along
//! it, how far into the room, which way it faces*. Nothing derived is stored: the
//! placement in a particular room is the outline plus the recipe, worked out at read
//! time (`docs/PLAN-blueprints.md`, decision 1). Both the distance as captured **and**
//! the mode that says how it is interpreted ride the record, so switching a dimension
//! between fixed and percentage is a change of mode, never a recomputation that could
//! drift from what the author saw.
//!
//! **Placements are written against the coarse outline** (see `blueprint_geometry`), and
//! the fine outline rides beside it for checking findings. An item in a column nib is
//! outside the coarse outline and inside the fine one.
//!
//! **An item is the FF&E record as exported** (decision 5): family, type name,
//! category, and both property tiers verbatim. Sizes, heights and elevation are in the
//! properties and are read by name when needed, not lifted into typed fields here.

use serde::{Deserialize, Serialize};

use super::blueprint_geometry::{edges, Pt};

/// A plan point, millimetres, in the blueprint's own frame (the room's centroid is the
/// origin). On the wire as an object, like every other point here.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl From<Pt> for Point {
    fn from(p: Pt) -> Self {
        Point { x: p.0, y: p.1 }
    }
}

impl From<Point> for Pt {
    fn from(p: Point) -> Self {
        (p.x, p.y)
    }
}

/// The room's outline at the two tolerances. See `blueprint_geometry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    /// Jogs under about 350 mm removed. **Edge indices in a placement refer to this
    /// outline**, counter-clockwise, edge `i` running from vertex `i` to vertex `i + 1`.
    pub coarse: Vec<Point>,
    /// Corners only (about 30 mm). What "is this item inside the room" is checked against.
    pub fine: Vec<Point>,
}

/// How `Placement::along_mm` is read in a room of another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlongMode {
    /// Keep this many mm from the edge's start.
    FixedFromStart,
    /// Keep this many mm from the edge's end (`edge_len_mm - along_mm` as captured).
    FixedFromEnd,
    /// Keep the same fraction of the edge.
    Percent,
}

/// How `Placement::off_mm` is read in a room of another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OffMode {
    /// Keep this many mm from the edge.
    Fixed,
    /// Keep the same fraction of the room's depth in front of the edge.
    Percent,
}

/// A free-standing item is checked for overlaps and sits where its footprint is. A wall
/// device (a switch, a socket, a rail: under 100 mm thick) is located by its wall and
/// height, carries no footprint check, and is left out of overlap findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemClass {
    Free,
    WallDevice,
}

/// An item's place in the room, in the room's own frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Index into `Outline::coarse`'s edges.
    pub edge: usize,
    /// Distance of the item's centre along the edge from its start, as captured. May lie
    /// outside `0..=edge_len_mm` only for an item with no edge beside it (`corner_anchored`).
    pub along_mm: f64,
    pub along_mode: AlongMode,
    /// Distance of the centre into the room from the edge, as captured.
    pub off_mm: f64,
    pub off_mode: OffMode,
    /// The edge's length at capture: what `Percent` is a fraction of, and what
    /// `FixedFromEnd` counts back from.
    pub edge_len_mm: f64,
    /// The room's depth in front of the edge at the item, at capture: what an `off_mm`
    /// `Percent` is a fraction of.
    pub depth_mm: f64,
    /// Rotation of the item's facing from the edge's inward normal, degrees, counter-clockwise.
    pub facing_deg: f64,
    /// The item had no edge whose span contains it (a corner of a notched room), so its
    /// nearest edge was used and `along_mm` falls outside the edge. Reported, not hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corner_anchored: bool,
}

impl Placement {
    /// The item's centre as captured, in the frame of `coarse`. Used to prove capture
    /// is lossless; the resolver for another room is a separate thing.
    pub fn centre_in(&self, coarse: &[Pt]) -> Option<Pt> {
        let e = *edges(coarse).get(self.edge)?;
        Some(e.point(self.along_mm, self.off_mm))
    }
}

/// An item that sits against, or inside, another: a run of casework, or a shelf in a
/// wardrobe. Independent percentages would squash a run (183 of 256 overlaps when a room
/// shrank 15%, in stage 0), so a follower keeps its gap to the item it follows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    /// The followed item's `BlueprintItem::id`.
    pub item: String,
    /// Along the edge, from the followed item's far side to this one's near side, mm.
    /// Negative when they overlap. Meaningless when `inside`.
    pub gap_mm: f64,
    /// Whether this item sits wholly within the followed one's footprint, rather than
    /// beside it.
    pub inside: bool,
}

/// One property as exported: the source's own name and the raw string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub name: String,
    pub value: String,
}

/// How an item is hosted, as the model said it when the item was captured: the facts the room-state audit
/// needs to tell a level-based item from one hung on a wall, a face or a line (`blueprint_audit::supported`).
///
/// **Absent on a blueprint captured before it existed, and absent means cannot tell** -- never "level-based".
/// The three fields are the ones an FF&E item carries (`Item::placement_type`, `ItemHost::kind`,
/// `ItemHost::face_hosted`), copied whole so the audit judges a layout item and a room's element by one rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hosting {
    /// The family's `FamilyPlacementType` by name (`OneLevelBased`, `WorkPlaneBased`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement_type: Option<String>,
    /// The category of the element hosting it (`Levels`, `Walls`, `Ceilings`), when something does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_kind: Option<String>,
    /// Hosted on a face of another element rather than the element as a whole.
    #[serde(default)]
    pub face_hosted: bool,
}

/// One shared nested family inside an item, as its host's family defines it: what comes with the host.
///
/// **By family, type and depth, never by element id**: an id names an instance in one model, and the question is
/// whether two hosts carry the same parts. Depth is how many families down it sits (1 for a direct child), so a
/// bracket nested in a bracket is not the same part as one beside it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KitPart {
    pub depth: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlueprintItem {
    /// The Revit element id in the model it was captured from. Identifies the item within
    /// the blueprint; it names nothing in another model.
    pub id: String,
    /// The family. Absent until the extractor that pushed this item carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    pub type_name: String,
    pub category: String,
    pub class: ItemClass,
    /// Removed from the blueprint but kept: it can be added back, and an earlier
    /// revision's settings imported onto it. Never deleted.
    #[serde(default)]
    pub excluded: bool,
    pub placement: Placement,
    /// Footprint size in plan, mm: along the facing direction, then across it.
    pub size_mm: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follow>,
    /// Instance properties as exported, in name order.
    #[serde(default)]
    pub properties: Vec<Property>,
    /// Type properties as exported, in name order.
    #[serde(default)]
    pub type_properties: Vec<Property>,
    /// How it was hosted when captured (see `Hosting`); absent on a blueprint captured before this existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosting: Option<Hosting>,
    /// What its family brings with it, sorted. **`None` is "not recorded", which is not "no parts"**: an item
    /// captured from a snapshot that cannot say (see `blueprint_capture::kit_of`) and a blueprint captured before
    /// this existed both read `None`, and the audit then says `kit_unknown` rather than agreeing. `Some(vec![])`
    /// is a family with no nested parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit: Option<Vec<KitPart>>,
    /// Where the family's origin (the point Revit places and moves) is from the middle of the item's footprint, in the item's
    /// own frame: along its facing, then to its left, millimetres. **A recipe puts the MIDDLE; Revit places the ORIGIN**, and
    /// for a bed or a desk they are a metre apart, so a placement that put the origin on the middle landed the item off by
    /// that offset. `None` is "not recorded" (a blueprint captured before this, or an item with no facing), never "zero":
    /// a task places such an item by its middle and says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_mm: Option<[f64; 2]>,
    /// Whether it was mirrored when captured: the item's own handedness, which a placement keeps (a blueprint is still
    /// never mirrored into a room of the other hand). `None` is "not recorded", never "not mirrored": a task then places
    /// the family as it comes and says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirrored: Option<bool>,
    /// A line based item's two ends, each a recipe against the room's edges like any point (`None` for every other item, and
    /// for one captured before this existed). `placement` stays the MIDDLE of the line, so a follower, a nudge, the audit
    /// and the viewer keep working on a point; only a consumer that places or draws it as a line reads this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<LineEnds>,
    /// `contract::Item::height_mm` as captured. `None` on a blueprint captured before this existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<f64>,
}

/// The two ends of a line based item (see `BlueprintItem::line`). A `Placement` per end, `facing_deg` along the line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineEnds {
    pub start: Placement,
    pub end: Placement,
    /// `contract::ItemCurve::height_mm`, as captured: what the face the line lies on is found by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<f64>,
}

impl BlueprintItem {
    /// The height the item was MEASURED at above its room's level, mm: a line's from its curve, else its point's.
    pub fn measured_height_mm(&self) -> Option<f64> {
        self.line.as_ref().and_then(|l| l.height_mm).or(self.height_mm)
    }

    /// A short, stable fingerprint of WHERE this item's recipe puts it: the edge, how far along and how far in (each
    /// with its mode), the edge length and depth they were measured against, and the facing.
    ///
    /// What a room's override is made against (`ItemOverride::base`). When a new revision moves the item, the hash
    /// changes and a nudge that was right for the old recipe is held and flagged instead of riding silently on the
    /// new one. **Not the item's type or size**: a re-specified item that stays where it was must not strand its room's
    /// nudges. Distances to a tenth of a millimetre and the facing to a hundredth of a degree, so a re-capture's
    /// float noise does not change it.
    pub fn recipe_hash(&self) -> String {
        let p = &self.placement;
        let text = format!(
            "{}|{:.1}|{:?}|{:.1}|{:?}|{:.1}|{:.1}|{:.2}",
            p.edge, p.along_mm, p.along_mode, p.off_mm, p.off_mode, p.edge_len_mm, p.depth_mm, p.facing_deg
        );
        // FNV-1a, 64 bit: nothing here is secret, and it must not change between Rust versions the way the std
        // hasher is free to.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

/// A door of the room the blueprint was captured from. **Orientation only**: doors are already
/// placed in the model, and a blueprint never creates one. They exist so that two rotations
/// that fit a room's shape equally well (a rectangle fits twice, half a turn apart) can be told
/// apart by where the doors are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlueprintDoor {
    /// The Revit element id, in the model it was captured from.
    pub id: String,
    /// Index into `Outline::coarse`'s edges: the edge the door lies on.
    pub edge: usize,
    /// Distance of the door's centre along that edge from its start, mm.
    pub along_mm: f64,
    /// The edge's length at capture.
    pub edge_len_mm: f64,
    /// The door's extent along the edge, mm.
    pub width_mm: f64,
}

/// A room layout sheet as a task and a blueprint push carry it: the layout of the sheets to make for
/// a room. A blueprint no longer stores these (they are library sheets bound to it, plan decision 27);
/// a task takes a copy when it is made. **Layout only**: no tags (decision 24), and the sheet's number, name and id are kept to
/// recognise it on a re-push and are never used on assignment (the Revit side generates those
/// from the target room).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlueprintSheet {
    /// The sheet's `ElementId` in its document. With `document_title`, its identity on a re-push.
    pub revit_sheet_id: String,
    pub document_title: String,
    /// As in the source model: informational.
    pub sheet_number: String,
    #[serde(default)]
    pub sheet_name: String,
    /// The paper size the extractor measured from the title block, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_mm: Option<crate::sheets::SheetSize>,
    /// The figures and the outline of the room the sheet was made for, as the library holds them. Only an exported
    /// bundle fills them: imported into another project the blueprint's room is not there to read again, and
    /// without the outline the sheet's views could not be carried to another room. A Revit push leaves them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_summary: Option<crate::sheets::RoomSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub room_outline: Vec<[f64; 2]>,
    /// The sheet as duHast exports it (viewports with sheet positions and types, schedules),
    /// opaque to the server like a library sheet's body.
    pub sheet: serde_json::Value,
}

/// Everything one revision of a blueprint holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RevisionContent {
    pub outline: Outline,
    pub items: Vec<BlueprintItem>,
    /// Absent in a revision written before doors were captured, which is not "no doors".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<BlueprintDoor>,
}

/// What capture left out, as numbers: a silence would read as "there was nothing there".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// Components of another instance; they move with their parent.
    pub nested: usize,
    /// No footprint, so no position the recipe could be written against.
    pub no_footprint: usize,
}
