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
    // A line based family on a ceiling, a floor, a wall face or a level is judged by its two ends in plan
    // (`Layout::ends`): a populate task places it along them. On anything else it hangs where a plan cannot judge it.
    if placement == "CurveBased" {
        let placeable = h.host_kind.as_deref().map(str::trim).is_some_and(|k| {
            k.eq_ignore_ascii_case("levels")
                || (h.face_hosted && ["ceilings", "floors", "walls"].iter().any(|f| k.eq_ignore_ascii_case(f)))
        });
        return if placeable { Support::Yes } else { Support::No(Unsupported::Placement) };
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

#[cfg(test)]
mod tests {
    use super::face_of;
    use roommate_shared::settings::BlueprintAuditPolicy;

    use crate::service::blueprint_audit::*;
    use crate::service::blueprint_geometry::Pt;
    use crate::service::blueprint_model::{Hosting, ItemClass};

    fn policy() -> BlueprintAuditPolicy {
        BlueprintAuditPolicy::default()
    }

    fn level_hosting() -> Hosting {
        Hosting {
            placement_type: Some("OneLevelBased".into()),
            host_kind: None,
            face_hosted: false,
        }
    }

    fn item(id: &str, code: Option<&str>, at: Pt) -> Layout {
        Layout {
            gone: None,
            id: id.to_string(),
            code: code.map(str::to_string),
            type_name: format!("type-{id}"),
            family_name: None,
            centre: at,
            facing: (1.0, 0.0),
            ends: None,
            hosting: Some(level_hosting()),
            class: ItemClass::Free,
            kit: None,
            mirrored: None,
            parameters: Vec::new(),
        }
    }

    fn element(id: &str, code: Option<&str>, at: Pt) -> Element {
        Element {
            id: id.to_string(),
            unique_id: Some(format!("u-{id}")),
            code: code.map(str::to_string),
            type_name: format!("type-{id}"),
            family_name: None,
            centre: Some(at),
            insertion: None,
            facing: Some((1.0, 0.0)),
            ends: None,
            hosting: level_hosting(),
            kit: None,
            mirrored: None,
            properties: None,
            placed_item: None,
            placed_code: None,
            source_item: None,
            ring: None,
            type_properties: None,
        }
    }

    fn count(a: &Audit, kind: VerdictKind) -> usize {
        a.counts.get(&kind).copied().unwrap_or(0)
    }

    #[test]
    fn supported_needs_the_placement_type_and_the_host_together() {
        let h = |p: Option<&str>, k: Option<&str>, face: bool| {
            supported(Some(&Hosting {
                placement_type: p.map(str::to_string),
                host_kind: k.map(str::to_string),
                face_hosted: face,
            }))
        };
        assert_eq!(Support::Yes, h(Some("OneLevelBased"), None, false));
        assert_eq!(Support::Yes, h(Some("TwoLevelsBased"), None, false));
        assert_eq!(
            Support::Yes,
            h(Some("WorkPlaneBased"), Some("Levels"), false),
            "a work plane that is a level"
        );
        assert_eq!(Support::Yes, h(Some("OneLevelBased"), Some("Levels"), false));
        // The cases measured on a real model that one fact alone gets wrong:
        assert_eq!(Support::No(Unsupported::FaceHosted), h(Some("WorkPlaneBased"), None, true));
        for host in ["Roofs", "Stairs", "Generic Models"] {
            assert_eq!(
                Support::No(Unsupported::FaceHosted),
                h(Some("WorkPlaneBased"), Some(host), true),
                "{host}"
            );
        }
        // a ceiling's underside, a floor's top, a wall's face and a level's plane (where a floor item is placed) are judged by plan point
        for host in ["Ceilings", "Floors", "Levels", " ceilings ", "Walls"] {
            assert_eq!(Support::Yes, h(Some("WorkPlaneBased"), Some(host), true), "{host}");
        }
        assert_eq!(
            Support::No(Unsupported::FaceHosted),
            h(Some("OneLevelBased"), Some("Ceilings"), true),
            "only a work plane family hangs on a face"
        );
        assert_eq!(
            Support::No(Unsupported::Placement),
            h(Some("OneLevelBasedHosted"), None, false),
            "wall hosted, host empty"
        );
        assert_eq!(
            Support::No(Unsupported::Placement),
            h(Some("CurveBased"), None, false),
            "line based, host empty"
        );
        assert_eq!(
            Support::No(Unsupported::WorkPlaneNotOnLevel),
            h(Some("WorkPlaneBased"), None, false),
            "`<not associated>`"
        );
        assert_eq!(Support::No(Unsupported::Placement), h(Some("OneLevelBased"), Some("Floors"), false));
        // Cannot tell is not level-based:
        assert_eq!(Support::No(Unsupported::PlacementUnknown), h(None, None, false));
        assert_eq!(Support::No(Unsupported::PlacementUnknown), supported(None));
        assert_eq!(
            Support::Yes,
            h(Some("WorkPlaneBased"), Some(" levels "), false),
            "a category name is compared without case"
        );
    }

    #[test]
    fn unsupported_items_are_flagged_on_either_side_and_never_compared_or_counted_missing() {
        let mut wall = element("socket", Some("GPO"), (0.0, 0.0));
        wall.hosting = Hosting {
            placement_type: Some("OneLevelBasedHosted".into()),
            host_kind: Some("Walls".into()),
            face_hosted: false,
        };
        let mut layout_socket = item("gpo", Some("GPO"), (0.0, 0.0));
        layout_socket.hosting = wall.hosting.clone().into();
        let a = audit(
            &[layout_socket, item("bed", Some("BED"), (3000.0, 0.0))],
            &[wall, element("b", Some("BED"), (3000.0, 0.0))],
            true,
            &policy(),
        );
        assert_eq!(2, count(&a, VerdictKind::UnsupportedHost));
        assert_eq!(0, count(&a, VerdictKind::Missing), "an item out of scope is not missing");
        assert_eq!(0, count(&a, VerdictKind::Foreign), "an element out of scope is not foreign");
        assert_eq!(1, count(&a, VerdictKind::InPlace));
        let why: Vec<Unsupported> = a.verdicts.iter().filter_map(|v| v.unsupported).collect();
        assert_eq!(vec![Unsupported::Placement, Unsupported::Placement], why);
    }

    #[test]
    fn a_face_hosted_flag_names_what_the_face_belongs_to() {
        let h = |k: Option<&str>| Hosting {
            placement_type: Some("WorkPlaneBased".into()),
            host_kind: k.map(str::to_string),
            face_hosted: true,
        };
        assert_eq!(Some("Walls".to_string()), face_of(Unsupported::FaceHosted, Some(&h(Some(" Walls ")))));
        assert_eq!(None, face_of(Unsupported::FaceHosted, Some(&h(None))), "the model did not say");
        assert_eq!(
            None,
            face_of(Unsupported::Placement, Some(&h(Some("Walls")))),
            "only a face hosted flag says it"
        );
    }
}
