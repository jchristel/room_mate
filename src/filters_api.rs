//! Saved filter sets: named lists of the viewer's plan filters, one JSON document each, kept with the project so they can
//! be shared and reused.
//!
//! **A set is what the viewer's Filters menu holds**, the rules a person built to see something on the plan. The
//! viewer keeps its working copy in the browser; this is the copy that outlives the browser and that colleagues can load.
//! Layout and rules are `reports_api`'s: beside the project settings, never inside them, so a malformed set cannot fail a
//! boot-validated settings file.
//!
//! ```text
//! <projects_dir>/
//!   filters/
//!     <project-id>/
//!       <set-id>.json        one saved filter set
//! ```
//!
//! **The rules are carried as opaque JSON**, not typed here: their shape belongs to the viewer (`viewer/filters.ts`),
//! which sanitises anything it loads (`restoreFilters`), so a second typed copy in Rust would be a rule that can drift.
//! What this module does check is what protects the store: a path-safe id, a name, at most `MAX_RULES` rules, each an
//! object.

use std::path::{Path, PathBuf};

use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::http_error::{projects_dir, to_http};
use crate::state::{is_path_safe_component, Shared};

/// The most rules one set may hold. The viewer's own limit is the same number.
pub const MAX_RULES: usize = 40;

/// A file-name-safe id from a name: lower case, runs of anything else become one `-`. The viewer makes the same id
/// (`setIdFor`), so a set saved by a person and one saved by a model under the same name are the same set.
pub fn id_for_name(name: &str) -> String {
    let mut id = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_end_matches('-');
    let id: String = id.chars().take(60).collect();
    let id = id.trim_end_matches('-').to_string();
    if id.is_empty() {
        "filters".to_string()
    } else {
        id
    }
}

/// One saved set, whole.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedFilterSet {
    /// Stable id, and the file name. Path-safe, checked on save.
    pub id: String,
    /// What a person calls it. Renaming changes this and not the id.
    pub name: String,
    /// The viewer's rules, verbatim.
    pub filters: Vec<serde_json::Value>,
}

/// One row of the list: enough to render the menu without reading every document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedFilterSetSummary {
    pub id: String,
    pub name: String,
    pub rules: usize,
}

impl From<&SavedFilterSet> for SavedFilterSetSummary {
    fn from(set: &SavedFilterSet) -> Self {
        Self { id: set.id.clone(), name: set.name.clone(), rules: set.filters.len() }
    }
}

/// Typed failure; each transport maps it itself.
#[derive(Debug)]
pub enum FilterSetsError {
    /// The state wasn't built from a settings directory (in-memory tests).
    NotFileBacked,
    NotFound(String),
    /// An id that cannot be a file name, a body that disagrees with the path, or rules that are not rules.
    Invalid(String),
    Internal(anyhow::Error),
}

/// Where one project's saved filter sets live.
fn project_dir(projects_dir: &Path, project_id: &str) -> Result<PathBuf, FilterSetsError> {
    if !is_path_safe_component(project_id) {
        return Err(FilterSetsError::Invalid(format!("project id {project_id:?} cannot be a directory name")));
    }
    Ok(projects_dir.join("filters").join(project_id))
}

fn set_path(projects_dir: &Path, project_id: &str, set_id: &str) -> Result<PathBuf, FilterSetsError> {
    if !is_path_safe_component(set_id) {
        return Err(FilterSetsError::Invalid(format!("filter set id {set_id:?} cannot be a file name")));
    }
    Ok(project_dir(projects_dir, project_id)?.join(format!("{set_id}.json")))
}

/// Every saved filter set for one project, by name.
///
/// **A rotten file is skipped rather than failing the list**, as the settings and reports lists do: this is the list
/// someone opens to notice a broken one, so it has to stay usable while one exists.
pub fn list_sets(projects_dir: &Path, project_id: &str) -> Result<Vec<SavedFilterSetSummary>, FilterSetsError> {
    let dir = project_dir(projects_dir, project_id)?;
    let Ok(entries) = std::fs::read_dir(&dir) else {
        // No directory yet simply means nobody has saved one.
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        match read_file(&path) {
            Ok(set) => out.push(SavedFilterSetSummary::from(&set)),
            Err(e) => tracing::warn!("skipping unreadable saved filter set {}: {e:#}", path.display()),
        }
    }
    out.sort_by_key(|row| row.name.to_lowercase());
    Ok(out)
}

pub fn get_set(projects_dir: &Path, project_id: &str, set_id: &str) -> Result<SavedFilterSet, FilterSetsError> {
    let path = set_path(projects_dir, project_id, set_id)?;
    if !path.exists() {
        return Err(FilterSetsError::NotFound(format!(
            "no saved filter set {set_id:?} for project {project_id:?}"
        )));
    }
    read_file(&path).map_err(FilterSetsError::Internal)
}

fn read_file(path: &Path) -> anyhow::Result<SavedFilterSet> {
    let bytes = std::fs::read(path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Write one set, creating the project's directory if this is its first. **Temp then rename**, so a reader never sees
/// half a document. A body whose id disagrees with the path is refused rather than renamed to match.
pub fn save_set(
    projects_dir: &Path,
    project_id: &str,
    set_id: &str,
    set: &SavedFilterSet,
) -> Result<(), FilterSetsError> {
    if set.id != set_id {
        return Err(FilterSetsError::Invalid(format!(
            "filter set id {:?} in the body does not match {set_id:?} in the path",
            set.id
        )));
    }
    if set.name.trim().is_empty() {
        return Err(FilterSetsError::Invalid("a saved filter set needs a name".to_string()));
    }
    if set.filters.len() > MAX_RULES {
        return Err(FilterSetsError::Invalid(format!("a filter set holds at most {MAX_RULES} filters")));
    }
    if set.filters.iter().any(|rule| !rule.is_object()) {
        return Err(FilterSetsError::Invalid("every filter in a set must be an object".to_string()));
    }
    let path = set_path(projects_dir, project_id, set_id)?;
    let dir = path.parent().expect("a set path always has a parent");
    std::fs::create_dir_all(dir).map_err(|e| FilterSetsError::Internal(e.into()))?;

    let json = serde_json::to_vec_pretty(set).map_err(|e| FilterSetsError::Internal(e.into()))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, &json).map_err(|e| FilterSetsError::Internal(e.into()))?;
    std::fs::rename(&temp, &path).map_err(|e| FilterSetsError::Internal(e.into()))?;
    tracing::info!("saved filter set {set_id} for project {project_id}");
    Ok(())
}

pub fn delete_set(projects_dir: &Path, project_id: &str, set_id: &str) -> Result<(), FilterSetsError> {
    let path = set_path(projects_dir, project_id, set_id)?;
    if !path.exists() {
        return Err(FilterSetsError::NotFound(format!(
            "no saved filter set {set_id:?} for project {project_id:?}"
        )));
    }
    std::fs::remove_file(&path).map_err(|e| FilterSetsError::Internal(e.into()))?;
    tracing::info!("deleted filter set {set_id} for project {project_id}");
    Ok(())
}

// ---------------------------------------------------------------------------
// Axum adapters
// ---------------------------------------------------------------------------

pub async fn http_list_sets(
    State(state): State<Shared>,
    UrlPath(project_id): UrlPath<String>,
) -> Result<Json<Vec<SavedFilterSetSummary>>, (StatusCode, String)> {
    let dir = projects_dir(&state)?;
    list_sets(&dir, &project_id).map(Json).map_err(to_http)
}

pub async fn http_get_set(
    State(state): State<Shared>,
    UrlPath((project_id, set_id)): UrlPath<(String, String)>,
) -> Result<Json<SavedFilterSet>, (StatusCode, String)> {
    let dir = projects_dir(&state)?;
    get_set(&dir, &project_id, &set_id).map(Json).map_err(to_http)
}

pub async fn http_save_set(
    State(state): State<Shared>,
    UrlPath((project_id, set_id)): UrlPath<(String, String)>,
    Json(set): Json<SavedFilterSet>,
) -> Result<Json<SavedFilterSet>, (StatusCode, String)> {
    let dir = projects_dir(&state)?;
    save_set(&dir, &project_id, &set_id, &set).map_err(to_http)?;
    Ok(Json(set))
}

pub async fn http_delete_set(
    State(state): State<Shared>,
    UrlPath((project_id, set_id)): UrlPath<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let dir = projects_dir(&state)?;
    delete_set(&dir, &project_id, &set_id).map_err(to_http)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("roommate-filters-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn set(id: &str, name: &str) -> SavedFilterSet {
        SavedFilterSet {
            id: id.to_string(),
            name: name.to_string(),
            filters: vec![serde_json::json!({ "entity": "ffe", "action": "hide" })],
        }
    }

    #[test]
    fn test_save_then_read_round_trips_the_rules_verbatim() {
        let dir = temp_dir("round-trip");
        save_set(&dir, "House A", "chairs", &set("chairs", "Chairs")).unwrap();

        let read = get_set(&dir, "House A", "chairs").unwrap();
        assert_eq!(read.name, "Chairs");
        assert_eq!(read.filters[0]["action"], "hide");
        assert_eq!(list_sets(&dir, "House A").unwrap()[0].rules, 1);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The viewer makes the same ids (`setIdFor` in `filterSets.test.ts`): one name, one file, whoever saved it.
    #[test]
    fn test_a_name_makes_the_same_id_the_viewer_makes() {
        assert_eq!(id_for_name("Chairs by room!"), "chairs-by-room");
        assert_eq!(id_for_name("  CHAIRS   by room "), "chairs-by-room");
        assert_eq!(id_for_name("../../etc"), "etc");
        assert_eq!(id_for_name("???"), "filters");
    }

    #[test]
    fn test_a_project_with_none_saved_lists_none() {
        let dir = temp_dir("empty");
        assert!(list_sets(&dir, "House A").unwrap().is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_a_rotten_file_is_skipped_rather_than_failing_the_list() {
        let dir = temp_dir("rotten");
        save_set(&dir, "House A", "good", &set("good", "Good one")).unwrap();
        std::fs::write(dir.join("filters").join("House A").join("bad.json"), b"{ not json").unwrap();

        let listed = list_sets(&dir, "House A").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "good");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_what_is_not_a_set_is_refused_by_name() {
        let dir = temp_dir("refused");
        let unsafe_id = save_set(&dir, "House A", "../escape", &set("../escape", "Escape")).unwrap_err();
        assert!(matches!(unsafe_id, FilterSetsError::Invalid(m) if m.contains("cannot be a file name")));
        let mismatch = save_set(&dir, "House A", "one", &set("two", "Two")).unwrap_err();
        assert!(matches!(mismatch, FilterSetsError::Invalid(m) if m.contains("does not match")));
        let mut junk = set("junk", "Junk");
        junk.filters.push(serde_json::json!("not a rule"));
        assert!(matches!(save_set(&dir, "House A", "junk", &junk), Err(FilterSetsError::Invalid(_))));
        let mut many = set("many", "Many");
        many.filters = vec![serde_json::json!({}); MAX_RULES + 1];
        assert!(matches!(save_set(&dir, "House A", "many", &many), Err(FilterSetsError::Invalid(_))));
        assert!(matches!(
            save_set(&dir, "House A", "x", &set("x", "  ")),
            Err(FilterSetsError::Invalid(_))
        ));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_delete_removes_it_and_says_so_when_it_was_not_there() {
        let dir = temp_dir("delete");
        save_set(&dir, "House A", "gone", &set("gone", "Gone")).unwrap();
        delete_set(&dir, "House A", "gone").unwrap();
        assert!(list_sets(&dir, "House A").unwrap().is_empty());
        assert!(matches!(delete_set(&dir, "House A", "gone"), Err(FilterSetsError::NotFound(_))));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn test_a_save_leaves_no_temp_file() {
        let dir = temp_dir("temp");
        save_set(&dir, "House A", "clean", &set("clean", "Clean")).unwrap();
        let files: Vec<String> = std::fs::read_dir(dir.join("filters").join("House A"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, ["clean.json"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
