//! The instance parameters a project copies from a blueprint, per family (`Settings::blueprint_parameters`): which are
//! offered to tick, which values a task writes, and when the audit says an element's differ.
//!
//! **Copied as captured, in every room** (decided 2026-12-06). A value that follows a room's shape, a wall finish's
//! width, is right only in a room the size of the source; the audit then reports it and a person fits it. Nothing here
//! works out a value.
//!
//! **A value Revit could not give is not a value.** The export writes `None`, `no Value` or `Exception: ...` for a
//! parameter it could not read; writing those back, or calling an element different from them, would be wrong in both
//! directions, so they are left out of what a task writes and out of the comparison.

use std::collections::{BTreeMap, BTreeSet};

use roommate_shared::settings::{ticked_parameters, FamilyParameters};
use roommate_shared::settings_api::{BlueprintParameterFamily, BlueprintParameterUse, BlueprintParametersResponse};

use super::blueprint_model::Property;
use crate::blueprints::{self, BlueprintError};

/// Two numbers closer than this are one value: the export writes the same length as `1182.0` and `1182.00000000`.
const SAME_NUMBER: f64 = 0.01;

/// Whether `value` is something Revit gave, not the export's way of saying it could not.
pub fn readable(value: &str) -> bool {
    let v = value.trim();
    !(v.is_empty() || v == "None" || v == "no Value" || v.starts_with("Exception:"))
}

/// The ticked instance parameters of `family` among `properties`, with the value each has. A ticked name the item does not
/// carry, or carries unreadably, is left out.
pub fn ticked_values(properties: &[Property], family: Option<&str>, all: &[FamilyParameters]) -> Vec<Property> {
    ticked_parameters(all, family)
        .iter()
        .filter_map(|name| properties.iter().find(|p| &p.name == name && readable(&p.value)).cloned())
        .collect()
}

/// Whether two exported values are the same: numbers within a hundredth, anything else exactly (after trimming).
pub fn same_value(a: &str, b: &str) -> bool {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => (x - y).abs() <= SAME_NUMBER,
        _ => a.trim() == b.trim(),
    }
}

/// The names, among the ticked `wanted`, whose value on the element differs. **`found` of `None` is "the element's
/// properties are not known"** (a push from an extension that sent none): nothing is called different then. An element
/// that has properties and lacks a ticked one differs; one that has it unreadable does not.
pub fn differing(wanted: &[Property], found: Option<&[Property]>) -> Vec<String> {
    let Some(found) = found else {
        return Vec::new();
    };
    wanted
        .iter()
        .filter(|w| match found.iter().find(|f| f.name == w.name) {
            None => true,
            Some(f) if !readable(&f.value) => false,
            Some(f) => !same_value(&w.value, &f.value),
        })
        .map(|w| w.name.clone())
        .collect()
}

/// The families the project's blueprints (current revisions, excluded items left out) carry, with their instance
/// parameters: what the settings page lets a person tick.
pub fn list(projects_dir: &std::path::Path, project: &str) -> Result<BlueprintParametersResponse, BlueprintError> {
    // family -> (items, parameter -> (items, distinct values, first readable value))
    type Seen = (u32, BTreeMap<String, (u32, BTreeSet<String>, String)>);
    let mut families: BTreeMap<String, Seen> = BTreeMap::new();
    let mut without = 0u32;
    for summary in blueprints::list(projects_dir, project)? {
        let blueprint = blueprints::load(projects_dir, project, &summary.id)?;
        let Some(revision) = blueprint.current() else {
            continue;
        };
        for item in revision.content.items.iter().filter(|i| !i.excluded) {
            let Some(family) = item.family_name.as_deref().filter(|f| !f.trim().is_empty()) else {
                without += 1;
                continue;
            };
            let entry = families.entry(family.to_string()).or_default();
            entry.0 += 1;
            for p in &item.properties {
                let seen = entry.1.entry(p.name.clone()).or_default();
                seen.0 += 1;
                if readable(&p.value) {
                    if seen.2.is_empty() {
                        seen.2 = p.value.trim().to_string();
                    }
                    seen.1.insert(p.value.trim().to_string());
                }
            }
        }
    }
    let mut families: Vec<BlueprintParameterFamily> = families
        .into_iter()
        .map(|(family, (items, parameters))| {
            let mut parameters: Vec<BlueprintParameterUse> = parameters
                .into_iter()
                .map(|(name, (items, values, example))| BlueprintParameterUse {
                    name,
                    items,
                    values: u32::try_from(values.len()).unwrap_or(u32::MAX),
                    example,
                })
                .collect();
            parameters.sort_by_key(|p| p.name.to_lowercase());
            BlueprintParameterFamily { family, items, parameters }
        })
        .collect();
    families.sort_by_key(|f| f.family.to_lowercase());
    Ok(BlueprintParametersResponse { families, items_without_family: without })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, value: &str) -> Property {
        Property { name: name.to_string(), value: value.to_string() }
    }

    fn ticked(family: &str, names: &[&str]) -> Vec<FamilyParameters> {
        vec![FamilyParameters {
            family: family.to_string(),
            parameters: names.iter().map(|n| n.to_string()).collect(),
        }]
    }

    #[test]
    fn test_only_the_ticked_names_of_the_items_own_family_are_taken() {
        let props = vec![p("WIDTH_BVN", "1182.0"), p("Void_Width", "300.0"), p("Gone", "None")];
        let all = ticked("WLWA", &["WIDTH_BVN", "Gone", "Absent"]);
        assert_eq!(ticked_values(&props, Some("WLWA"), &all), vec![p("WIDTH_BVN", "1182.0")]);
        assert!(
            ticked_values(&props, Some("Other"), &all).is_empty(),
            "a name ticked for one family is not another's"
        );
        assert!(ticked_values(&props, None, &all).is_empty());
    }

    #[test]
    fn test_numbers_are_the_same_when_the_export_writes_them_differently() {
        assert!(same_value("1182.0", "1182.00000000"));
        assert!(!same_value("1182.0", "1140.0"));
        assert!(same_value(" Tile ", "Tile"));
        assert!(!same_value("Tile", "tile"), "text is compared exactly");
    }

    #[test]
    fn test_an_element_differs_where_it_lacks_or_changes_a_ticked_value_and_unknown_is_not_different() {
        let wanted = vec![p("WIDTH_BVN", "1182.0"), p("Mark", "A")];
        let element = vec![p("WIDTH_BVN", "1140.0"), p("Other", "x")];
        assert_eq!(differing(&wanted, Some(&element)), vec!["WIDTH_BVN".to_string(), "Mark".to_string()]);
        assert!(differing(&wanted, None).is_empty(), "no properties recorded is not a difference");
        let unreadable = vec![p("WIDTH_BVN", "no Value"), p("Mark", "A")];
        assert!(
            differing(&wanted, Some(&unreadable)).is_empty(),
            "a value Revit could not give is not a difference"
        );
    }

    #[test]
    fn test_an_unreadable_value_is_not_a_value() {
        for v in ["", "  ", "None", "no Value", "Exception: boom"] {
            assert!(!readable(v), "{v:?}");
        }
        assert!(readable("0"));
    }
}
