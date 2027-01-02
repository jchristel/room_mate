//! What is accepted of a mapping, overrides and additions before they are stored.

use super::*;
use crate::blueprints::BlueprintError;

pub(super) fn clean_mapping(mapping: Mapping) -> Result<Mapping, BlueprintError> {
    if [
        mapping.shift.is_some(),
        mapping.edge_map.is_some(),
        mapping.frame.is_some(),
    ]
    .iter()
    .filter(|b| **b)
    .count()
        > 1
    {
        return bad("a mapping is a shift, an edge map or a box, not more than one".to_string());
    }
    let mapping = match mapping.frame {
        Some(f) => Mapping { frame: Some(f.checked().map_err(BlueprintError::Invalid)?), ..mapping },
        None => mapping,
    };
    if mapping.edge_map.as_ref().is_some_and(|m| m.len() > MAX_EDGES) {
        return bad(format!("an edge map names at most {MAX_EDGES} edges"));
    }
    Ok(mapping)
}

/// The overrides as they are kept: one per item, none that change nothing, none out of range.
pub fn clean_overrides(overrides: Vec<ItemOverride>) -> Result<Vec<ItemOverride>, BlueprintError> {
    if overrides.len() > MAX_OVERRIDES {
        return bad(format!("an assignment holds at most {MAX_OVERRIDES} item overrides"));
    }
    let mut out: Vec<ItemOverride> = Vec::new();
    for o in overrides {
        if o.item_id.trim().is_empty() {
            return bad("an item override names an item".to_string());
        }
        if o.dx_mm.abs() > MAX_NUDGE_MM || o.dy_mm.abs() > MAX_NUDGE_MM {
            return bad(format!(
                "item {:?}: a nudge is at most {MAX_NUDGE_MM} mm; that is a different place",
                o.item_id
            ));
        }
        if o.rotate_deg.abs() > 360 {
            return bad(format!("item {:?}: a rotation is at most 360 degrees either way", o.item_id));
        }
        if out.iter().any(|x| x.item_id == o.item_id) {
            return bad(format!("item {:?} has more than one override; an item has one", o.item_id));
        }
        if !o.is_noop() {
            out.push(o);
        }
    }
    Ok(out)
}

/// The additions as they are kept: unique ids that begin `add-`, each cloning something, none out of range.
pub fn clean_additions(additions: Vec<ItemAddition>) -> Result<Vec<ItemAddition>, BlueprintError> {
    if additions.len() > MAX_ADDITIONS {
        return bad(format!("an assignment holds at most {MAX_ADDITIONS} additions"));
    }
    let mut out: Vec<ItemAddition> = Vec::new();
    for a in additions {
        if !a.id.starts_with(ADDITION_PREFIX) || a.id.len() == ADDITION_PREFIX.len() {
            return bad(format!("an addition's id begins {ADDITION_PREFIX:?} and goes on (got {:?})", a.id));
        }
        if a.clone_of.trim().is_empty() {
            return bad(format!("addition {:?} says which blueprint item it is a copy of", a.id));
        }
        if a.along_mm.abs() > MAX_ADDITION_MM || a.off_mm.abs() > MAX_ADDITION_MM {
            return bad(format!("addition {:?}: a distance is at most {MAX_ADDITION_MM} mm", a.id));
        }
        if a.facing_deg.abs() > 360 {
            return bad(format!("addition {:?}: a facing is at most 360 degrees either way", a.id));
        }
        if out.iter().any(|x| x.id == a.id) {
            return bad(format!("two additions are called {:?}", a.id));
        }
        out.push(a);
    }
    Ok(out)
}

/// Stamp each override that has no `base` with the recipe hash of its item in the revision being pinned. One whose
/// item is not in that revision keeps none: there is nothing to have been made against.
pub(super) fn stamp_bases(
    overrides: Vec<ItemOverride>,
    items: &[crate::service::blueprint_model::BlueprintItem],
) -> Vec<ItemOverride> {
    overrides
        .into_iter()
        .map(|mut o| {
            if o.base.is_none() {
                o.base = items.iter().find(|i| i.id == o.item_id).map(|i| i.recipe_hash());
            }
            o
        })
        .collect()
}
