//! Which items the audit judges at all, and why it does not judge the rest.
//!
//! One rule, `supported`, applied to a layout item and a room's element alike, so a blueprint item and the
//! element a task placed for it can never be judged by different rules.

use serde::Serialize;

use crate::service::blueprint_model::Hosting;

/// The family placement types an item can have and still be judged by a point in plan: sitting on a level, or
/// on a work plane that is a level, a ceiling, a floor or a wall face (`supported`). Anything else hangs on something the plan point cannot judge.
pub(super) const LEVEL_PLACEMENTS: [&str; 3] = ["OneLevelBased", "TwoLevelsBased", "WorkPlaneBased"];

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

/// What a face hosted item's face belongs to, as the model names it, for the flag's text.
pub(super) fn face_of(why: Unsupported, hosting: Option<&Hosting>) -> Option<String> {
    (why == Unsupported::FaceHosted)
        .then(|| hosting.and_then(|h| h.host_kind.as_deref()).map(|k| k.trim().to_string()))
        .flatten()
        .filter(|k| !k.is_empty())
}
