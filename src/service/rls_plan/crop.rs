//! A plan view's crop in another room: each side keeps the offset it had from the template room's box.

use super::*;
use crate::service::blueprint_geometry::{rotate, Pt};
use crate::service::rls_turn::{view_turn, ViewTurn};
use serde_json::Value;

pub(super) fn bounds(ring: &[Pt]) -> Option<([f64; 2], [f64; 2])> {
    let first = ring.first()?;
    let mut lo = [first.0, first.1];
    let mut hi = lo;
    for p in ring {
        lo = [lo[0].min(p.0), lo[1].min(p.1)];
        hi = [hi[0].max(p.0), hi[1].max(p.1)];
    }
    (hi[0] > lo[0] && hi[1] > lo[1]).then_some((lo, hi))
}

/// The template plan view's crop box, `(min, max)` in its model's frame, mm, as duHast exported it (`min_x`..`max_y`,
/// or `min`/`max` points).
pub(super) fn template_crop(sheet: &Value) -> Option<([f64; 2], [f64; 2])> {
    let port = sheet.get("view_ports")?.as_array()?.iter().find(|p| {
        p.get("vp_type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("floor plan"))
    })?;
    let b = port.get("view")?.get("bounding_box")?;
    let corner = |key: &str| Some([num(b.get(key)?, "x")?, num(b.get(key)?, "y")?]);
    let (lo, hi) = match (num(b, "min_x"), num(b, "min_y"), num(b, "max_x"), num(b, "max_y")) {
        (Some(a), Some(c), Some(d), Some(e)) => ([a, c], [d, e]),
        _ => (corner("min")?, corner("max")?),
    };
    let (lo, hi) = ([lo[0].min(hi[0]), lo[1].min(hi[1])], [lo[0].max(hi[0]), lo[1].max(hi[1])]);
    (hi[0] > lo[0] && hi[1] > lo[1]).then_some((lo, hi))
}

/// Where the new plan view's crop goes: **the template crop's offset from its room's bounding box, side by side,
/// kept in this room.** The template's crop is a person's framing of THEIR room (a margin for dimensions on one
/// side, a side cut tight); centring a crop of the template's size, or the room plus a fixed margin, on another
/// room loses it, and on the room the sheet was made from it made a bigger view than the original. Both boxes are
/// axis-aligned in their own model's frame, which is the crop box's frame for a plan whose crop is not rotated
/// (duHast exports the crop's Min and Max, not its transform). The fixed-mm offsets are paper-independent, so the
/// view keeps the template's scale and a larger room gets a larger crop by exactly its own growth.
///
/// **A room at an angle to its template is measured in the turned view's own axes** (`rls_turn::view_turn`): its
/// box is taken with the room turned back by the view's turn, so the offsets land on the same sides of the room as
/// on the template, and the crop is that rectangle turned about its centre (see [`PlanCrop`]).
pub fn plan_crop(sheet: &Value, template: &[Pt], target: &[Pt]) -> Option<PlanCrop> {
    plan_crop_turned(sheet, template, target, view_turn(template, target))
}

/// [`plan_crop`] with the turn decided by the caller, round every point of `target`: a set of adjacent rooms
/// (`rls_set`) passes all its rooms' points and the set's own turn (`rls_turn::set_turn`), and gets the template's
/// framing round the whole set.
pub fn plan_crop_turned(sheet: &Value, template: &[Pt], target: &[Pt], turn: Option<ViewTurn>) -> Option<PlanCrop> {
    let (clo, chi) = template_crop(sheet)?;
    let (tlo, thi) = bounds(template)?;
    let deg = turn.map_or(0.0, |t| t.angle_deg);
    let seen: Vec<Pt> = target.iter().map(|&p| rotate(p, -deg)).collect();
    let (glo, ghi) = bounds(&seen)?;
    let offsets = CropOffsets {
        left: tlo[0] - clo[0],
        right: chi[0] - thi[0],
        bottom: tlo[1] - clo[1],
        top: chi[1] - thi[1],
    };
    let mut min = [glo[0] - offsets.left, glo[1] - offsets.bottom];
    let mut max = [ghi[0] + offsets.right, ghi[1] + offsets.top];
    if !(max[0] > min[0] && max[1] > min[1]) {
        return None;
    }
    if turn.is_some() {
        // the turned rectangle's centre back in the model, with the corners it has before the turn
        let half = ((max[0] - min[0]) / 2.0, (max[1] - min[1]) / 2.0);
        let centre = rotate(((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0), deg);
        min = [centre.0 - half.0, centre.1 - half.1];
        max = [centre.0 + half.0, centre.1 + half.1];
    }
    Some(PlanCrop { min, max, offsets_mm: offsets, turn })
}
