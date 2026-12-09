//! One assigned room as a drawing needs it: the audit's verdicts beside the room's outline, where the blueprint puts each
//! item, and every element of the room with its footprint and properties.
//!
//! **Nothing here judges or places anything.** The verdicts are the audit's and the places are the resolver's; this
//! only puts them in one answer so a page can draw them and a panel can show an element's properties without a second
//! read of the project's FF&E and without a second rule about which element is which.

use serde::Serialize;

use super::reads::{audit_with_resolution, AssignmentAudit};
use super::Element;
use crate::assignments;
use crate::service::blueprint_geometry::Pt;
use crate::service::blueprint_model::{Outline, Property};
use crate::service::blueprint_resolve::Placed;
use crate::service::ServiceError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct PropertyView {
    pub name: String,
    pub value: String,
}

/// One element of the room.
#[derive(Debug, Clone, Serialize)]
pub struct ElementView {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub type_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    /// The outer outline of its footprint, project plan frame, millimetres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footprint: Option<Vec<Pt>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centre: Option<Pt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facing: Option<Pt>,
    /// A line based element's two ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<[Pt; 2]>,
    /// The blueprint item a task placed it for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placed_item: Option<String>,
    pub properties: Vec<PropertyView>,
    pub type_properties: Vec<PropertyView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditView {
    #[serde(flatten)]
    pub audit: AssignmentAudit,
    /// The room's outline, project frame. Empty when the room has no outline to draw.
    pub outline: Outline,
    /// Where the blueprint puts each of its items in this room; empty when the blueprint does not fit.
    pub placements: Vec<Placed>,
    /// Named apart from the audit's own `elements`, which is a count.
    pub room_elements: Vec<ElementView>,
    /// What this room does differently from the blueprint (its item overrides), so each can be taken back.
    pub changes: Vec<crate::service::blueprint_deviation::Change>,
}

fn properties(list: &Option<Vec<Property>>) -> Vec<PropertyView> {
    list.iter()
        .flatten()
        .map(|p| PropertyView { name: p.name.clone(), value: p.value.clone() })
        .collect()
}

fn element_view(e: &Element) -> ElementView {
    ElementView {
        id: e.id.clone(),
        unique_id: e.unique_id.clone(),
        code: e.code.clone(),
        type_name: e.type_name.clone(),
        family_name: e.family_name.clone(),
        footprint: e.ring.clone(),
        centre: e.centre,
        facing: e.facing,
        ends: e.ends,
        placed_item: e.placed_item.clone(),
        properties: properties(&e.properties),
        type_properties: properties(&e.type_properties),
    }
}

/// An assignment's room as a drawing needs it. `Ok(None)` when the project has no such assignment or its room has gone.
pub fn audit_view(
    state: &AppState,
    projects_dir: &std::path::Path,
    project: &str,
    assignment_id: &str,
) -> Result<Option<AuditView>, ServiceError> {
    Ok(
        audit_with_resolution(state, projects_dir, project, assignment_id)?.map(|(audit, resolution)| {
            let room_elements = audit.elements.iter().map(element_view).collect();
            AuditView {
                audit,
                outline: resolution.outline,
                placements: resolution.placements,
                room_elements,
                changes: assignments::list_raw(projects_dir, project)
                    .ok()
                    .and_then(|all| all.into_iter().find(|a| a.id == assignment_id))
                    .map(|a| crate::service::blueprint_deviation::changes(projects_dir, project, &a))
                    .unwrap_or_default(),
            }
        }),
    )
}
