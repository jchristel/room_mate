//! What the audit reads and what it answers: the layout item and the room's element it is given, and the verdict,
//! the room's state and the audit it gives back. Plain data; the rules are in `support`, `pairing` and `mod.rs`.

use std::collections::BTreeMap;

use serde::Serialize;

use super::support::{supported, Support, Unsupported};
use crate::service::blueprint_geometry::Pt;
use crate::service::blueprint_model::{Hosting, ItemClass, KitPart, Property};

/// A blueprint item as the audit reads it: where the resolver puts it in this room, with the room's own
/// overrides already applied (an excluded item is simply not here).
#[derive(Debug, Clone)]
pub struct Layout {
    pub id: String,
    pub code: Option<String>,
    pub type_name: String,
    pub family_name: Option<String>,
    /// Centre in the project's plan frame, millimetres.
    pub centre: Pt,
    /// Unit vector of the facing, same frame.
    pub facing: Pt,
    /// A line based item's two ends, same frame; `None` for every other item.
    pub ends: Option<[Pt; 2]>,
    /// How it was hosted when captured; `None` on a blueprint captured before that was recorded.
    pub hosting: Option<Hosting>,
    pub class: ItemClass,
    /// What its family brings with it; `None` when the blueprint was captured before that was recorded.
    pub kit: Option<Vec<KitPart>>,
    /// Whether it was captured mirrored; `None` when not recorded.
    pub mirrored: Option<bool>,
    /// The instance parameters the project ticked for its family, with the values the blueprint has
    /// (`blueprint_parameters::ticked_values`). Empty when none is ticked: nothing is compared then.
    pub parameters: Vec<Property>,
    /// What became of the element a task placed for this item when none in the room is it (`tasks::ledger`);
    /// `None` when no task placed one, or one still is in the room.
    pub gone: Option<Gone>,
}

/// Why a layout item with a ledger row has no element in the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    RemovedByHand,
    MovedOut,
    NotYetSeen,
}

impl Gone {
    /// What the row of the ledger says about an element no push has put in the room.
    ///
    /// `elsewhere`: the model holds it, in another room. Otherwise it is absent, and that means a deletion only when a
    /// push **taken after the task placed it** has been read: an older one cannot know it. Either stamp that cannot be
    /// read gives `NotYetSeen`, the answer that does nothing.
    pub fn of(elsewhere: bool, placed_at: &str, latest_push: Option<&str>) -> Self {
        let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
        if elsewhere {
            Self::MovedOut
        } else if let (Some(placed), Some(pushed)) = (at(placed_at), latest_push.and_then(at))
            && pushed > placed
        {
            Self::RemovedByHand
        } else {
            Self::NotYetSeen
        }
    }

    pub(super) fn kind(self) -> VerdictKind {
        match self {
            Self::RemovedByHand => VerdictKind::RemovedByHand,
            Self::MovedOut => VerdictKind::MovedOut,
            Self::NotYetSeen => VerdictKind::NotYetSeen,
        }
    }
}

impl Layout {
    pub(super) fn support(&self) -> Support {
        match (&self.hosting, self.class) {
            (Some(_), _) => supported(self.hosting.as_ref()),
            (None, ItemClass::WallDevice) => Support::No(Unsupported::WallDevice),
            (None, ItemClass::Free) => Support::Assumed,
        }
    }
}

/// An element of the room as the audit reads it: a HOST (a nested component is a part of its host's family and is
/// never judged on its own).
#[derive(Debug, Clone)]
pub struct Element {
    pub id: String,
    pub unique_id: Option<String>,
    pub code: Option<String>,
    pub type_name: String,
    pub family_name: Option<String>,
    /// The middle of its footprint, else its insertion point; project plan frame, millimetres. `None` when the
    /// model gave it neither.
    pub centre: Option<Pt>,
    /// The instance's origin (the point Revit moves), same frame. `None` when the model gave none.
    pub insertion: Option<Pt>,
    pub facing: Option<Pt>,
    /// A line based element's two ends, same frame; `None` for every other element.
    pub ends: Option<[Pt; 2]>,
    pub hosting: Hosting,
    /// What its family brings with it; `None` when the snapshot cannot say (see `blueprint_capture::kit_of`).
    pub kit: Option<Vec<KitPart>>,
    /// Whether it is mirrored; `None` when the snapshot cannot say.
    pub mirrored: Option<bool>,
    /// Its instance properties; `None` when the push carried none, which is not "no parameters".
    pub properties: Option<Vec<Property>>,
    /// The item of THIS blueprint a task placed this element for (`tasks::ledger`); `None` when no task did.
    pub placed_item: Option<String>,
    /// That item's type code in the revision the task placed it from. An element that still has it while the item now has
    /// another was retyped by the blueprint, not by a person.
    pub placed_code: Option<String>,
    /// Set only when the assignment's room IS a room the blueprint was captured from and this element's id is a layout
    /// item's id: a blueprint item's id is the Revit element id it was captured from, so there the id names the item at
    /// any distance. Never set in another room, where the ids mean nothing. Not a ledger record: nothing is removed on it.
    pub source_item: Option<String>,
    /// The outer outline of its footprint, same frame; `None` for an element with no footprint. Only drawn
    /// (`view`): no verdict reads it.
    pub ring: Option<Vec<Pt>>,
    /// Its type's properties, as the property panel shows them next to the instance's. Only shown, never compared.
    pub type_properties: Option<Vec<Property>>,
}

/// What a verdict says. Ordered so a summary reads from fine to needs-a-person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    /// Right thing, right place and facing.
    InPlace,
    /// Right host, right place, different parts inside: a nested family changed, or the family was reloaded
    /// with other parts. **Never `in_place`**, because a person cannot see it on the plan. Reported only: a
    /// nested instance can be changed through its host alone, and a family reload is refused.
    KitDiffers,
    /// Right thing, right place and facing, but mirrored when the blueprint item is not, or the reverse. Reported only:
    /// moving and turning an element does not change its handedness.
    MirrorDiffers,
    /// Right thing, right place and facing, but an instance parameter the project ticked for its family has another value
    /// than the blueprint's, or the element lacks it. Reported only: a fitted value (a width that follows its wall) is a
    /// person's, and nothing here knows which of the two is right.
    ParametersDiffer,
    /// Right thing, near its place but not in it (or facing the wrong way).
    Moved,
    /// Right code, found in the room, but with no location to judge (the room's fit is unusable).
    PresentByCode,
    /// A layout item with nothing in the room that is it.
    Missing,
    /// A task placed an element for this item and the push that has been read since says it is not in the model: a
    /// person deleted it. **Not `missing`**: an update must not put back what a person took out. Reported only.
    RemovedByHand,
    /// A task placed an element for this item and it is still in the model, but in another room. Not `missing` for the
    /// same reason, and never touched. Reported only.
    MovedOut,
    /// A task placed an element for this item and the latest push is older than the placing, so the room as read
    /// cannot say whether it is there. Not `missing`: an update now would place a second one. Reported only.
    NotYetSeen,
    /// Right code, in the room, but too far from any item of that code to be one of them.
    Extra,
    /// More elements of a code the layout has than the layout has items.
    Surplus,
    /// An element whose code the layout does not have at all: not the blueprint's.
    Foreign,
    /// Something else stands where a layout item should.
    Substituted,
    /// A task placed this element for an item the layout no longer has: the revision dropped it, or this room leaves it
    /// out. The only element an update removes, and only because the record says RoomMate put it there. Not counted
    /// against the score, like an extra.
    Retired,
    /// No type code, so nothing can be matched. Flagged and nothing else.
    NoCode,
    /// Out of scope in this iteration. Flagged and nothing else.
    UnsupportedHost,
}

/// Which side of the comparison a flag is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// A blueprint item.
    Layout,
    /// An element of the room.
    Room,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub kind: VerdictKind,
    /// The blueprint item, when the verdict is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// The element of the room, when the verdict is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The type of the element, or of the item when there is no element.
    pub type_name: String,
    /// The family of the element, when the verdict is about one and the model said: what a removal is called in a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    /// Centre to centre, millimetres, for a pair.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_mm: Option<f64>,
    /// Facing difference in degrees, for a pair whose facing both sides state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_deg: Option<f64>,
    /// For `no_code` and `unsupported_host`: which side, and for the latter why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<Unsupported>,
    /// For a `face_hosted` flag: what the face belongs to as the model names it (`Walls`, `Roofs`, `Stairs`...), so a person
    /// reads "face hosted: wall" and not a bare "unsupported host". Absent when the model did not say, or for another reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_kind: Option<String>,
    /// For a matched pair: whether the two hosts carry the same parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kit: Option<KitState>,
    /// A matched pair whose handedness differs, both sides stating it: said on a `moved` pair too, which a move leaves
    /// mirrored the other way.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mirror_differs: bool,
    /// The ticked parameters whose value differs between the two sides of a matched pair, by name. Said on a `moved` pair too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parameters_differ: Vec<String>,
    /// For a pair whose kits differ: the parts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kit_diff: Option<KitDiff>,
    /// Set when something other than place made the pair: a task's record, or, past the near tolerance, being the only
    /// one of its code on each side. Left out for a pair made by place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paired_by: Option<PairedBy>,
    /// Where the thing the verdict is about stands, project plan frame, millimetres: the element's middle, or the item's
    /// when there is no element. Only what pairs a removal with the add that takes its place (`blueprint_impact`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_mm: Option<Pt>,
    /// For a matched pair: where the element's origin is in the project's plan frame, millimetres, as the server read it.
    /// What a session checks the live element against before moving it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_mm: Option<Pt>,
    /// For a matched pair: where the element's origin is from the middle of its footprint, in its own frame (along its
    /// facing, then to its left), millimetres. The same offset any instance of the family has, so it is what turns the
    /// item's middle into the point to move the origin to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_mm: Option<[f64; 2]>,
}

/// What made a pair, when place did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairedBy {
    /// A task placed this element for this item (`tasks::ledger`): a record, not an inference, at any distance.
    Ledger,
    /// The room is one the blueprint was captured from and the element carries the item's own Revit id. A fact about
    /// that room only, and weaker than a ledger record: a person may have copied or replaced the element since.
    SourceId,
    /// One item and one element of the code, so nothing else either could be. An inference, never a proof: a person
    /// may have deleted the original and placed another on purpose.
    Count,
}

/// Whether a matched host carries the blueprint's parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KitState {
    Same,
    Differs,
    /// One side cannot say (an older snapshot or blueprint): no evidence, **never agreement**, as a door gap
    /// with no door on either side is not agreement.
    Unknown,
}

/// What differs between a layout item's parts and an element's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KitDiff {
    /// In the blueprint's kit and not the element's.
    pub missing: Vec<KitPart>,
    /// In the element's and not the blueprint's.
    pub extra: Vec<KitPart>,
}

/// How much the audit can say about the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomState {
    /// Nothing in the room: every layout item is missing and a populate fills it.
    Empty,
    /// No element here is on record as placed by a task: matched by code and place, an inference.
    Untracked,
    /// A task placed every element in the room for this blueprint.
    Tracked,
    /// A task placed some of them; the rest are matched by code and place.
    Mixed,
    /// The blueprint does not fit the room (`edge_count_differs`, `mirror_image`, `no_fit`), so there are no
    /// expected positions: presence by code only.
    CannotJudge,
}

#[derive(Debug, Clone, Serialize)]
pub struct Audit {
    pub state: RoomState,
    /// The tolerances the verdicts were judged by, so an answer carries what it was measured against.
    pub place_tolerance_mm: f64,
    pub near_tolerance_mm: f64,
    pub turn_tolerance_deg: f64,
    /// How many layout items and room elements were looked at.
    pub layout_items: usize,
    pub elements: usize,
    /// Layout items judged on a hosting the blueprint did not record (an older blueprint): an assumption,
    /// counted so it is visible.
    pub placement_assumed: usize,
    /// Matched hosts whose kit could not be compared because one side cannot say.
    pub kit_unknown: usize,
    pub counts: BTreeMap<VerdictKind, usize>,
    pub verdicts: Vec<Verdict>,
}
