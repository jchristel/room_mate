//! The room-state audit: which FF&E in a room is the assigned blueprint's, by code and by place.
//!
//! The resolver answers "where would this blueprint put its items in this room" and reads no existing FF&E.
//! This answers the question beside it: set that layout against what the room actually holds, and say, per
//! element and per item, whether it is **in place**, **moved**, **missing**, **extra**, **surplus**,
//! **foreign**, **substituted**, **mirrored the other way**, or one of the two things nothing is done about (`no_code`,
//! `unsupported_host`). Everything here is a read: it moves, adds and removes nothing.
//!
//! Two axes, judged separately because they fail separately. **Code** (the project's type-code parameter, the
//! same identity the tag rules use) answers "is this the right thing"; **location** answers "is it in the right
//! place". There is deliberately no family-and-type-name fallback: a wrong match here would move or remove a
//! real element.
//!
//! **What a task placed is on record** (`tasks::ledger`): such an element is paired to the item it was placed
//! for, and the room says so (`Tracked`, `Mixed`). A verdict about any other element is an inference from code
//! and place, never a proof.
//!
//! **An item a task placed an element for, with no such element in the room,** is not `missing`: it reads
//! `removed_by_hand`, `moved_out` or `not_yet_seen` (`Gone`), so an update never puts back what a person took out
//! or places a second one before the push that would show the first.
//!
//! **What this does NOT judge yet:** `drifted` (a placed element that moved reads `moved`), `retired`,
//! `retyped_by_hand`, `component_edited` (a nested instance's own properties differ: the blueprint stores no nested
//! instances) and the height check (`height_differs`).
//!
//! The pure part is [`audit`] over [`Layout`] and [`Element`], so it is tested without a server; `reads` makes
//! those from an assignment and the project's FF&E.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::blueprint_geometry::Pt;
use super::blueprint_model::{Hosting, ItemClass, KitPart, Property};
use roommate_shared::settings::BlueprintAuditPolicy;

mod reads;
mod view;
pub use reads::{audit_assignment, audit_basis, audit_content, read_ffe, AssignmentAudit};
pub use view::{audit_view, AuditView};

/// The family placement types an item can have and still be judged by a point in plan: sitting on a level, or
/// on a work plane that is a level, a ceiling, a floor or a wall face (`supported`). Anything else hangs on something the plan point cannot judge.
const LEVEL_PLACEMENTS: [&str; 3] = ["OneLevelBased", "TwoLevelsBased", "WorkPlaneBased"];

/// Why an item is not judged (`unsupported_host`). A reason a person can act on, never a bare "no".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unsupported {
    /// The model did not say how the family is placed (an older snapshot, or an older duHast): cannot tell,
    /// which is not the same as level-based.
    PlacementUnknown,
    /// Hosted by a method the plan point cannot judge: a wall or ceiling to host it, a line, or something else.
    Placement,
    /// Hosted on a face of another element (a ceiling, a roof, stairs, another family).
    FaceHosted,
    /// A work-plane family that names no level.
    WorkPlaneNotOnLevel,
    /// A blueprint item with no hosting recorded that is a wall device by its size (an older blueprint).
    WallDevice,
}

/// Whether an item is judged by the audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Yes,
    /// A blueprint item captured before hosting was recorded, taken as level-based because nothing says
    /// otherwise. Counted, so the answer says how much of it rests on an assumption.
    Assumed,
    No(Unsupported),
}

/// The one rule that separates what the first iteration acts on from what it only flags, applied to a layout
/// item and a room's element alike.
///
/// **Measured on a real model** (2026-11-28, 822 FF&E instances): the family placement type alone would accept
/// about 90 face-hosted work-plane items, and `host` alone would accept the wall-hosted and line-based ones,
/// whose `Host` is empty. So both are needed:
/// supported = a placement type of `OneLevelBased`, `TwoLevelsBased` or `WorkPlaneBased`, **and** not
/// face-hosted (except a work plane family on a ceiling, a floor or a level's plane, see below), **and** a host that is a Level (a work-plane family MUST name one; the other two may have none).
///
/// A category is read by its English name (`Levels`), which is how the extractor sends it; a Revit run in
/// another language would flag every work-plane item, which is the safe side and visible in the counts.
pub fn supported(hosting: Option<&Hosting>) -> Support {
    let Some(h) = hosting else {
        return Support::No(Unsupported::PlacementUnknown);
    };
    let Some(placement) = h.placement_type.as_deref() else {
        return Support::No(Unsupported::PlacementUnknown);
    };
    // A line based family on a ceiling, a floor or a level is judged by its two ends in plan (`Layout::ends`): a populate
    // task places it along them. On anything else it hangs where a plan cannot judge it.
    if placement == "CurveBased" {
        let horizontal = h.host_kind.as_deref().map(str::trim).is_some_and(|k| {
            k.eq_ignore_ascii_case("levels")
                || (h.face_hosted && (k.eq_ignore_ascii_case("ceilings") || k.eq_ignore_ascii_case("floors")))
        });
        return if horizontal { Support::Yes } else { Support::No(Unsupported::Placement) };
    }
    if !LEVEL_PLACEMENTS.contains(&placement) {
        return Support::No(Unsupported::Placement);
    }
    if h.face_hosted {
        // A work plane family on the underside of a ceiling, the top of a floor, a wall's face or a level's plane stands where its plan point
        // is, like a level based one, and a populate task places it there (`service::hosted_face`). A level's plane reads
        // face hosted too, so the copy of a floor item placed on one is judged against the original. HEIGHT is not judged, as for
        // every item. Any other face (a roof, stairs, another family) still hangs on something the plan point cannot judge.
        let plane_or_horizontal_face = placement == "WorkPlaneBased"
            && h.host_kind.as_deref().is_some_and(|k| {
                ["ceilings", "floors", "levels", "walls"]
                    .iter()
                    .any(|face| k.trim().eq_ignore_ascii_case(face))
            });
        return if plane_or_horizontal_face {
            Support::Yes
        } else {
            Support::No(Unsupported::FaceHosted)
        };
    }
    let on_level = h.host_kind.as_deref().is_some_and(|k| k.trim().eq_ignore_ascii_case("levels"));
    match (placement, h.host_kind.as_deref()) {
        ("WorkPlaneBased", _) if !on_level => Support::No(Unsupported::WorkPlaneNotOnLevel),
        (_, Some(_)) if !on_level => Support::No(Unsupported::Placement),
        _ => Support::Yes,
    }
}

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

    fn kind(self) -> VerdictKind {
        match self {
            Self::RemovedByHand => VerdictKind::RemovedByHand,
            Self::MovedOut => VerdictKind::MovedOut,
            Self::NotYetSeen => VerdictKind::NotYetSeen,
        }
    }
}

impl Layout {
    fn support(&self) -> Support {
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

/// The parts one list has and the other lacks, as multisets: two of the same part against one is one part short.
fn multiset_difference(a: &[KitPart], b: &[KitPart]) -> Vec<KitPart> {
    let mut left: Vec<&KitPart> = b.iter().collect();
    let mut out = Vec::new();
    for part in a {
        if let Some(at) = left.iter().position(|q| *q == part) {
            left.swap_remove(at);
        } else {
            out.push(part.clone());
        }
    }
    out
}

fn compare_kit(layout: Option<&[KitPart]>, element: Option<&[KitPart]>) -> (KitState, Option<KitDiff>) {
    let (Some(want), Some(have)) = (layout, element) else {
        return (KitState::Unknown, None);
    };
    let (missing, extra) = (multiset_difference(want, have), multiset_difference(have, want));
    if missing.is_empty() && extra.is_empty() {
        (KitState::Same, None)
    } else {
        (KitState::Differs, Some(KitDiff { missing, extra }))
    }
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

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The signed difference of two unit vectors' headings, absolute, degrees in `0..=180`.
fn turn_between(a: Pt, b: Pt) -> f64 {
    (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1).to_degrees().abs()
}

/// Minimum-total-cost assignment of `rows` to `cols` (Hungarian, potentials form), for a cost matrix that is
/// not necessarily square. Returns, per row, the column it is paired with. Groups are the items of ONE code in
/// ONE room, so the cubic cost is a few elements.
fn assign(cost: &[Vec<f64>], rows: usize, cols: usize) -> Vec<Option<usize>> {
    if rows == 0 || cols == 0 {
        return vec![None; rows];
    }
    if rows > cols {
        // Solve the transpose and read the answer back.
        let t: Vec<Vec<f64>> = (0..cols).map(|c| (0..rows).map(|r| cost[r][c]).collect()).collect();
        let by_col = assign(&t, cols, rows);
        let mut out = vec![None; rows];
        for (c, r) in by_col.iter().enumerate() {
            if let Some(r) = r {
                out[*r] = Some(c);
            }
        }
        return out;
    }
    // rows <= cols: e-maxx's potentials form, 1-based.
    let (n, m) = (rows, cols);
    let mut u = vec![0.0_f64; n + 1];
    let mut v = vec![0.0_f64; m + 1];
    let mut p = vec![0_usize; m + 1];
    let mut way = vec![0_usize; m + 1];
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0_usize;
        let mut minv = vec![f64::INFINITY; m + 1];
        let mut used = vec![false; m + 1];
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (p[j0], f64::INFINITY, 0_usize);
            for j in 1..=m {
                if !used[j] {
                    let cur = cost[i0 - 1][j - 1] - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=m {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut out = vec![None; n];
    for j in 1..=m {
        if p[j] != 0 {
            out[p[j] - 1] = Some(j - 1);
        }
    }
    out
}

fn verdict_for_element(kind: VerdictKind, e: &Element) -> Verdict {
    Verdict {
        kind,
        item_id: None,
        element_id: Some(e.id.clone()),
        unique_id: e.unique_id.clone(),
        code: e.code.clone(),
        type_name: e.type_name.clone(),
        family_name: e.family_name.clone(),
        distance_mm: None,
        turn_deg: None,
        side: None,
        unsupported: None,
        host_kind: None,
        kit: None,
        mirror_differs: false,
        parameters_differ: Vec::new(),
        kit_diff: None,
        paired_by: None,
        seen_mm: None,
        origin_mm: None,
    }
}

/// An element's origin from the middle of its footprint, in its own frame; `None` without all three of centre, origin and facing.
fn origin_of(e: &Element) -> Option<[f64; 2]> {
    let (c, i, f) = (e.centre?, e.insertion?, e.facing?);
    let len = f.0.hypot(f.1);
    if len < 1e-9 {
        return None;
    }
    let f = (f.0 / len, f.1 / len);
    let d = (i.0 - c.0, i.1 - c.1);
    Some([d.0 * f.0 + d.1 * f.1, -d.0 * f.1 + d.1 * f.0])
}

fn verdict_for_item(kind: VerdictKind, l: &Layout) -> Verdict {
    Verdict {
        kind,
        item_id: Some(l.id.clone()),
        element_id: None,
        unique_id: None,
        code: l.code.clone(),
        type_name: l.type_name.clone(),
        family_name: None,
        distance_mm: None,
        turn_deg: None,
        side: None,
        unsupported: None,
        host_kind: None,
        kit: None,
        mirror_differs: false,
        parameters_differ: Vec::new(),
        kit_diff: None,
        paired_by: None,
        seen_mm: None,
        origin_mm: None,
    }
}

/// A layout item no element is: `missing`, unless a task placed one and it is gone (`Layout::gone`).
fn unmatched_item(l: &Layout) -> Verdict {
    verdict_for_item(l.gone.map_or(VerdictKind::Missing, Gone::kind), l)
}

fn flag(kind: VerdictKind, side: Side, why: Option<Unsupported>, mut v: Verdict) -> Verdict {
    v.kind = kind;
    v.side = Some(side);
    v.unsupported = why;
    v
}

/// What a face hosted item's face belongs to, as the model names it, for the flag's text.
fn face_of(why: Unsupported, hosting: Option<&Hosting>) -> Option<String> {
    (why == Unsupported::FaceHosted)
        .then(|| hosting.and_then(|h| h.host_kind.as_deref()).map(|k| k.trim().to_string()))
        .flatten()
        .filter(|k| !k.is_empty())
}

/// The `unsupported_host` flag for one side: why, and for a face hosted one what the face belongs to.
fn unsupported(side: Side, why: Unsupported, hosting: Option<&Hosting>, v: Verdict) -> Verdict {
    let mut v = flag(VerdictKind::UnsupportedHost, side, Some(why), v);
    v.host_kind = face_of(why, hosting);
    v
}

/// Set a layout against a room's elements.
///
/// `judge_location` is false when the blueprint does not fit the room, so the layout has no positions: the
/// audit then compares by code only and says `cannot_judge`.
pub fn audit(layout: &[Layout], elements: &[Element], judge_location: bool, policy: &BlueprintAuditPolicy) -> Audit {
    let mut verdicts: Vec<Verdict> = Vec::new();
    let mut placement_assumed = 0_usize;
    let mut kit_unknown = 0_usize;

    // Partition both sides. Order matters: an unsupported item is not asked for its code, because its code says
    // nothing the audit may act on.
    let mut items: Vec<&Layout> = Vec::new();
    for l in layout {
        match l.support() {
            Support::No(why) => verdicts.push(unsupported(
                Side::Layout,
                why,
                l.hosting.as_ref(),
                verdict_for_item(VerdictKind::UnsupportedHost, l),
            )),
            support => {
                if support == Support::Assumed {
                    placement_assumed += 1;
                }
                if l.code.is_none() {
                    verdicts.push(flag(
                        VerdictKind::NoCode,
                        Side::Layout,
                        None,
                        verdict_for_item(VerdictKind::NoCode, l),
                    ));
                } else {
                    items.push(l);
                }
            }
        }
    }
    let mut found: Vec<&Element> = Vec::new();
    for e in elements {
        // A task placed it for an item the layout does not have now. Only where positions are judged: a blueprint that
        // does not fit the room has no layout at all, and every element of it would read as retired.
        if judge_location
            && let Some(item_id) = e.placed_item.as_deref()
            && !layout.iter().any(|l| l.id == item_id)
        {
            let mut v = verdict_for_element(VerdictKind::Retired, e);
            v.item_id = Some(item_id.to_string());
            v.seen_mm = e.insertion;
            verdicts.push(v);
            continue;
        }
        match supported(Some(&e.hosting)) {
            Support::No(why) => verdicts.push(unsupported(
                Side::Room,
                why,
                Some(&e.hosting),
                verdict_for_element(VerdictKind::UnsupportedHost, e),
            )),
            _ if e.code.is_none() => {
                verdicts.push(flag(VerdictKind::NoCode, Side::Room, None, verdict_for_element(VerdictKind::NoCode, e)));
            }
            _ => found.push(e),
        }
    }

    let ledgered = elements.iter().filter(|e| e.placed_item.is_some()).count();
    let state = if elements.is_empty() {
        RoomState::Empty
    } else if !judge_location {
        RoomState::CannotJudge
    } else if ledgered == 0 {
        RoomState::Untracked
    } else if ledgered == elements.len() {
        RoomState::Tracked
    } else {
        RoomState::Mixed
    };

    if judge_location {
        match_by_place(&items, &found, policy, &mut verdicts);
        kit_unknown = verdicts.iter().filter(|v| v.kit == Some(KitState::Unknown)).count();
    } else {
        match_by_code(&items, &found, &mut verdicts);
    }

    let mut counts: BTreeMap<VerdictKind, usize> = BTreeMap::new();
    for v in &verdicts {
        *counts.entry(v.kind).or_default() += 1;
    }
    // A stable order, so the same room reads the same: by kind (fine to needs-a-person), then by what it names.
    verdicts.sort_by(|a, b| {
        (a.kind, a.item_id.as_deref(), a.element_id.as_deref()).cmp(&(
            b.kind,
            b.item_id.as_deref(),
            b.element_id.as_deref(),
        ))
    });
    Audit {
        state,
        place_tolerance_mm: policy.place_tolerance_mm,
        near_tolerance_mm: policy.near_tolerance_mm,
        turn_tolerance_deg: policy.turn_tolerance_deg,
        layout_items: layout.len(),
        elements: elements.len(),
        placement_assumed,
        kit_unknown,
        counts,
        verdicts,
    }
}

/// Middle to middle; infinite for an element the model gave no position, so it is never near anything.
fn centre_distance(l: &Layout, e: &Element) -> f64 {
    e.centre.map_or(f64::INFINITY, |c| dist(l.centre, c))
}

/// Which element each item of one code takes, and which of those pairs the ledger recorded rather than the match
/// worked out. Past `cap` every distance costs the same, so one far pair does not drag the others.
fn pair_one_code(items: &[&Layout], found: &[&Element], cap: f64) -> (Vec<Option<usize>>, Vec<bool>) {
    let mut pairing: Vec<Option<usize>> = vec![None; items.len()];
    let mut recorded = vec![false; items.len()];
    let mut claimed = vec![false; found.len()];
    for (i, l) in items.iter().enumerate() {
        let nearest = (0..found.len())
            .filter(|&j| !claimed[j] && found[j].centre.is_some() && found[j].placed_item.as_deref() == Some(&l.id))
            .min_by(|&a, &b| centre_distance(l, found[a]).total_cmp(&centre_distance(l, found[b])));
        if let Some(j) = nearest {
            pairing[i] = Some(j);
            recorded[i] = true;
            claimed[j] = true;
        }
    }
    let rest_items: Vec<usize> = (0..items.len()).filter(|&i| !recorded[i]).collect();
    let rest_elements: Vec<usize> = (0..found.len()).filter(|&j| !claimed[j]).collect();
    let cost: Vec<Vec<f64>> = rest_items
        .iter()
        .map(|&i| rest_elements.iter().map(|&j| centre_distance(items[i], found[j]).min(cap)).collect())
        .collect();
    for (row, column) in assign(&cost, rest_items.len(), rest_elements.len()).into_iter().enumerate() {
        pairing[rest_items[row]] = column.map(|c| rest_elements[c]);
    }
    (pairing, recorded)
}

/// The by-place match. **What a task placed is paired first**, to the item it was placed for, at any distance: the
/// record says which is which, so two of a code that swapped places read as two moved. An element whose code is no
/// longer its item's is not paired that way. The rest: within one code, pair items and elements by smallest total distance (not greedy nearest,
/// so two same-code items swap correctly); a pair beyond the near tolerance is not a pair, **unless it is the only
/// item and the only element of its code** (`PairedBy::Count`).
fn match_by_place(items: &[&Layout], found: &[&Element], policy: &BlueprintAuditPolicy, out: &mut Vec<Verdict>) {
    let codes_in_layout: BTreeSet<&str> = items.iter().filter_map(|l| l.code.as_deref()).collect();
    let codes: BTreeSet<&str> = codes_in_layout
        .iter()
        .copied()
        .chain(found.iter().filter_map(|e| e.code.as_deref()))
        .collect();
    // What no pairing took, kept for the substitution pass.
    let mut loose_items: Vec<&Layout> = Vec::new();
    let mut loose_elements: Vec<&Element> = Vec::new();
    // The cap that keeps one far pair from dragging the others: past it every pair costs the same, so the
    // optimum is chosen among the pairs that are in reach.
    let cap = 2.0 * policy.near_tolerance_mm.max(1.0);

    for code in &codes {
        let ls: Vec<&Layout> = items.iter().copied().filter(|l| l.code.as_deref() == Some(code)).collect();
        let es: Vec<&Element> = found.iter().copied().filter(|e| e.code.as_deref() == Some(code)).collect();
        let (pairing, recorded) = pair_one_code(&ls, &es, cap);
        // One of the code on each side: no other pairing exists, so the element is the item however far it has
        // gone (it is in the room, and so is the item). With several of a code the near tolerance stays, because
        // there a far element may be a different one placed on purpose, and pairing it would move it.
        let by_count = ls.len() == 1 && es.len() == 1 && es[0].centre.is_some();
        let mut taken = vec![false; es.len()];
        for (i, l) in ls.iter().enumerate() {
            let Some(j) = pairing[i] else {
                loose_items.push(l);
                continue;
            };
            let d = centre_distance(l, es[j]);
            if d > policy.near_tolerance_mm && !by_count && !recorded[i] {
                loose_items.push(l);
                continue;
            }
            taken[j] = true;
            let turn = es[j].facing.map(|f| turn_between(l.facing, f));
            let facing_agrees = turn.is_none_or(|t| t <= policy.turn_tolerance_deg);
            // Two lines are compared end by end, so one with the right middle and the wrong length or direction is not in
            // place; the worse end is the distance said.
            let d = match (l.ends, es[j].ends) {
                (Some([a, b]), Some([x, y])) => dist(a, x).max(dist(b, y)),
                _ => d,
            };
            let kind = if d <= policy.place_tolerance_mm && facing_agrees {
                VerdictKind::InPlace
            } else {
                VerdictKind::Moved
            };
            let (kit, kit_diff) = compare_kit(l.kit.as_deref(), es[j].kit.as_deref());
            let parameters_differ = super::blueprint_parameters::differing(&l.parameters, es[j].properties.as_deref());
            let mirror_differs = matches!((l.mirrored, es[j].mirrored), (Some(a), Some(b)) if a != b);
            // In place and in the right place, but not the same thing inside, or the other hand of it: never `in_place`.
            let kind = match kind {
                VerdictKind::InPlace if kit == KitState::Differs => VerdictKind::KitDiffers,
                VerdictKind::InPlace if mirror_differs => VerdictKind::MirrorDiffers,
                VerdictKind::InPlace if !parameters_differ.is_empty() => VerdictKind::ParametersDiffer,
                other => other,
            };
            let mut v = verdict_for_element(kind, es[j]);
            v.item_id = Some(l.id.clone());
            v.distance_mm = Some(d);
            v.turn_deg = turn;
            v.kit = Some(kit);
            v.mirror_differs = mirror_differs;
            v.parameters_differ = parameters_differ;
            v.kit_diff = kit_diff;
            v.paired_by = if recorded[i] {
                Some(PairedBy::Ledger)
            } else {
                (by_count && centre_distance(l, es[j]) > policy.near_tolerance_mm).then_some(PairedBy::Count)
            };
            v.seen_mm = es[j].insertion;
            v.origin_mm = origin_of(es[j]);
            out.push(v);
        }
        for (j, e) in es.iter().enumerate() {
            if !taken[j] {
                loose_elements.push(e);
            }
        }
    }

    let (item_done, element_done) = substitutions(&loose_items, &loose_elements, policy, out);

    // What is left, by code. Both sides left over: the same kind of thing is in the room but not where any item
    // is (extra) and the item is missing. Only elements left over: more than the layout wants (surplus), or a
    // code the layout never had (foreign). Only items left over: missing.
    for code in &codes {
        let ul: Vec<&Layout> = loose_items
            .iter()
            .enumerate()
            .filter(|(i, l)| !item_done[*i] && l.code.as_deref() == Some(code))
            .map(|(_, l)| *l)
            .collect();
        let ue: Vec<&Element> = loose_elements
            .iter()
            .enumerate()
            .filter(|(j, e)| !element_done[*j] && e.code.as_deref() == Some(code))
            .map(|(_, e)| *e)
            .collect();
        let extra_kind = if !ul.is_empty() {
            VerdictKind::Extra
        } else if codes_in_layout.contains(code) {
            VerdictKind::Surplus
        } else {
            VerdictKind::Foreign
        };
        out.extend(ul.iter().map(|l| unmatched_item(l)));
        out.extend(ue.iter().map(|e| verdict_for_element(extra_kind, e)));
    }
}

/// Substitution: something of ANOTHER code stands where an item should (within the place tolerance). It is one
/// finding, not a `foreign` plus a `missing`. Returns which loose items and elements it used.
fn substitutions(
    loose_items: &[&Layout],
    loose_elements: &[&Element],
    policy: &BlueprintAuditPolicy,
    out: &mut Vec<Verdict>,
) -> (Vec<bool>, Vec<bool>) {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, l) in loose_items.iter().enumerate() {
        for (j, e) in loose_elements.iter().enumerate() {
            if e.code != l.code
                && let Some(c) = e.centre
            {
                let d = dist(l.centre, c);
                if d <= policy.place_tolerance_mm {
                    pairs.push((d, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut item_done, mut element_done) = (vec![false; loose_items.len()], vec![false; loose_elements.len()]);
    for (d, i, j) in pairs {
        if item_done[i] || element_done[j] {
            continue;
        }
        item_done[i] = true;
        element_done[j] = true;
        let mut v = verdict_for_element(VerdictKind::Substituted, loose_elements[j]);
        v.item_id = Some(loose_items[i].id.clone());
        v.distance_mm = Some(d);
        out.push(v);
    }
    (item_done, element_done)
}

/// Presence by code, for a room the blueprint does not fit: no expected positions, so no pairing by place and
/// no distance. Counts only, per code.
fn match_by_code(items: &[&Layout], found: &[&Element], out: &mut Vec<Verdict>) {
    let codes_in_layout: BTreeSet<&str> = items.iter().filter_map(|l| l.code.as_deref()).collect();
    let codes: BTreeSet<&str> = codes_in_layout
        .iter()
        .copied()
        .chain(found.iter().filter_map(|e| e.code.as_deref()))
        .collect();
    for code in &codes {
        let ls: Vec<&&Layout> = items.iter().filter(|l| l.code.as_deref() == Some(code)).collect();
        let es: Vec<&&Element> = found.iter().filter(|e| e.code.as_deref() == Some(code)).collect();
        let both = ls.len().min(es.len());
        for (l, e) in ls.iter().zip(es.iter()).take(both) {
            let mut v = verdict_for_element(VerdictKind::PresentByCode, e);
            v.item_id = Some(l.id.clone());
            out.push(v);
        }
        out.extend(ls.iter().skip(both).map(|l| unmatched_item(l)));
        let more = if codes_in_layout.contains(code) {
            VerdictKind::Surplus
        } else {
            VerdictKind::Foreign
        };
        out.extend(es.iter().skip(both).map(|e| verdict_for_element(more, e)));
    }
}

#[cfg(test)]
mod tests;
