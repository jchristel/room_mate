//! The verdicts the audit builds, one constructor per shape: about an element, about an item, and the two flags
//! (`no_code`, `unsupported_host`) that name a side. Kept apart so `audit` and the pairing passes build them the same way.

use super::model::*;
use super::support::{face_of, Unsupported};
use crate::service::blueprint_model::Hosting;

pub(super) fn verdict_for_element(kind: VerdictKind, e: &Element) -> Verdict {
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
        at_mm: e.centre.or(e.insertion),
        origin_mm: None,
    }
}

/// An element's origin from the middle of its footprint, in its own frame; `None` without all three of centre, origin and facing.
pub(super) fn origin_of(e: &Element) -> Option<[f64; 2]> {
    let (c, i, f) = (e.centre?, e.insertion?, e.facing?);
    let len = f.0.hypot(f.1);
    if len < 1e-9 {
        return None;
    }
    let f = (f.0 / len, f.1 / len);
    let d = (i.0 - c.0, i.1 - c.1);
    Some([d.0 * f.0 + d.1 * f.1, -d.0 * f.1 + d.1 * f.0])
}

pub(super) fn verdict_for_item(kind: VerdictKind, l: &Layout) -> Verdict {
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
        at_mm: Some(l.centre),
        origin_mm: None,
    }
}

/// A layout item no element is: `missing`, unless a task placed one and it is gone (`Layout::gone`).
pub(super) fn unmatched_item(l: &Layout) -> Verdict {
    verdict_for_item(l.gone.map_or(VerdictKind::Missing, Gone::kind), l)
}

pub(super) fn flag(kind: VerdictKind, side: Side, why: Option<Unsupported>, mut v: Verdict) -> Verdict {
    v.kind = kind;
    v.side = Some(side);
    v.unsupported = why;
    v
}

/// The `unsupported_host` flag for one side: why, and for a face hosted one what the face belongs to.
pub(super) fn unsupported(side: Side, why: Unsupported, hosting: Option<&Hosting>, v: Verdict) -> Verdict {
    let mut v = flag(VerdictKind::UnsupportedHost, side, Some(why), v);
    v.host_kind = face_of(why, hosting);
    v
}
