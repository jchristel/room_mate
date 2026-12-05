//! Which sheets and which blueprints each room has, and how each arrived at the server.
//!
//! **Two routes, and both are facts about Revit.** *From Revit*: a person pushed it, so a library sheet naming the
//! room (`SheetRecord::covered_rooms`), or a blueprint captured from it (`BlueprintSummary::revit_rooms`). *From
//! Task*: a Revit session reported a task of the room done, so the sheets a create-RLS task made, or the blueprint a
//! populate or update task laid in. One document can be both. **An assignment is neither**: it is a request, and
//! nothing has happened in the model until a task says so.
//!
//! **A task counts by its attempts, not its state.** Resending or dismissing a task that once succeeded does not
//! take the sheet out of the model. Done with warnings is done. A dry run wrote nothing.
//!
//! **By model and room id**, because a room id is unique only within a model. Read from the authored files on every
//! call: only a read that asks for it pays for it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;

use super::ServiceError;
use crate::tasks::{Task, TaskKind, TaskState};

/// How a document arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Revit,
    Task,
}

/// One sheet (by number) or blueprint (by name) of a room.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Document {
    pub name: String,
    pub from_revit: bool,
    pub from_task: bool,
}

impl Document {
    /// "From Revit", "From Task", or both.
    pub fn origin(&self) -> &'static str {
        match (self.from_revit, self.from_task) {
            (true, true) => "From Revit and From Task",
            (false, true) => "From Task",
            _ => "From Revit",
        }
    }
}

/// What one room has, each list sorted by name with each name once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RoomDocuments {
    pub sheets: Vec<Document>,
    pub blueprints: Vec<Document>,
}

/// By `(model id, room id)`. A room with nothing is not in the map.
pub type DocumentIndex = BTreeMap<(String, String), RoomDocuments>;

/// The wire row of `GET /projects/{id}/room-documents`.
#[derive(Debug, Clone, Serialize)]
pub struct RoomDocumentsRow {
    pub model_id: String,
    pub room_id: String,
    #[serde(flatten)]
    pub documents: RoomDocuments,
}

/// A task made sheets and the session did not say which: the plug-in predates reporting them.
const UNNUMBERED: &str = "(number not reported)";

fn add(list: &mut Vec<Document>, name: &str, route: Route) {
    let i = match list.iter().position(|d| d.name == name) {
        Some(i) => i,
        None => {
            list.push(Document { name: name.to_string(), ..Document::default() });
            list.len() - 1
        }
    };
    match route {
        Route::Revit => list[i].from_revit = true,
        Route::Task => list[i].from_task = true,
    }
}

fn done(status: Option<TaskState>) -> bool {
    matches!(status, Some(TaskState::Completed | TaskState::CompletedWithWarnings))
}

fn add_task(out: &mut DocumentIndex, task: &Task, blueprint_names: &BTreeMap<String, String>) {
    if !task.attempts.iter().any(|a| done(a.status)) {
        return;
    }
    let mut entry = |room_id: &str, put: &dyn Fn(&mut RoomDocuments)| {
        put(out.entry((task.model_id.clone(), room_id.to_string())).or_default());
    };
    match task.kind {
        TaskKind::CreateRls | TaskKind::CreateRlsSet => {
            let mut numbers: BTreeSet<&str> = task
                .attempts
                .iter()
                .filter(|a| done(a.status))
                .flat_map(|a| &a.sheets)
                .map(String::as_str)
                .collect();
            if numbers.is_empty() {
                numbers.insert(UNNUMBERED);
            }
            let rooms = match &task.rls_set {
                Some(set) => set.rooms.iter().map(|r| r.room_id.as_str()).collect(),
                None => vec![task.room.room_id.as_str()],
            };
            for room in rooms {
                entry(room, &|d| numbers.iter().for_each(|n| add(&mut d.sheets, n, Route::Task)));
            }
        }
        TaskKind::PopulateRoom | TaskKind::UpdateRoom => {
            if task.kind == TaskKind::UpdateRoom && task.dry_run {
                return;
            }
            let Some(blueprint) = &task.blueprint else { return };
            let name = blueprint_names.get(&blueprint.id).unwrap_or(&blueprint.name);
            entry(&task.room.room_id, &|d| add(&mut d.blueprints, name, Route::Task));
        }
    }
}

pub fn index(projects_dir: &Path, project: &str) -> Result<DocumentIndex, ServiceError> {
    let internal = |what: &str, e: String| ServiceError::Internal(anyhow::anyhow!("reading the project's {what}: {e}"));
    let mut out = DocumentIndex::new();
    let sheets = crate::sheets::load_all(projects_dir, project).map_err(|e| internal("sheets", format!("{e:?}")))?;
    for sheet in &sheets {
        for room in sheet.covered_rooms() {
            add(
                &mut out.entry((room.model_id, room.room_id)).or_default().sheets,
                &sheet.sheet_number,
                Route::Revit,
            );
        }
    }
    let blueprints =
        crate::blueprints::list(projects_dir, project).map_err(|e| internal("blueprints", format!("{e:?}")))?;
    for blueprint in &blueprints {
        for room in &blueprint.revit_rooms {
            let key = (room.model_id.clone(), room.room_id.clone());
            add(&mut out.entry(key).or_default().blueprints, &blueprint.name, Route::Revit);
        }
    }
    let names: BTreeMap<String, String> = blueprints.into_iter().map(|b| (b.id, b.name)).collect();
    let tasks = crate::tasks::list_all(projects_dir, project).map_err(|e| internal("tasks", e.to_string()))?;
    for task in &tasks {
        add_task(&mut out, task, &names);
    }
    for entry in out.values_mut() {
        entry.sheets.sort_by(|a, b| a.name.cmp(&b.name));
        entry.blueprints.sort_by(|a, b| a.name.cmp(&b.name));
    }
    Ok(out)
}

/// The index as rows, in key order.
pub fn rows(projects_dir: &Path, project: &str) -> Result<Vec<RoomDocumentsRow>, ServiceError> {
    Ok(index(projects_dir, project)?
        .into_iter()
        .map(|((model_id, room_id), documents)| RoomDocumentsRow { model_id, room_id, documents })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheets::{PushRequest, PushedSheet, SheetRoom};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("roommate-room-documents-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sheet(id: &str, number: &str, covers: &[(&str, &str)]) -> PushedSheet {
        PushedSheet {
            revit_sheet_id: id.into(),
            document_title: "Doc".into(),
            sheet_number: number.into(),
            sheet_name: String::new(),
            room: None,
            blueprint: None,
            phase: None,
            room_summary: None,
            size_mm: None,
            room_outline: Vec::new(),
            rooms: Vec::new(),
            covers: covers
                .iter()
                .map(|(m, r)| SheetRoom { model_id: (*m).into(), room_id: (*r).into() })
                .collect(),
            sheet: serde_json::json!({}),
        }
    }

    fn task(kind: &str, room: &str, attempts: serde_json::Value, extra: serde_json::Value) -> Task {
        let mut value = serde_json::json!({
            "schema_version": 1, "id": "t", "kind": kind, "state": "dismissed", "model_id": "a",
            "room": { "room_id": room, "name": "r" }, "phase": "p", "created_at": "", "updated_at": "",
            "attempts": attempts
        });
        value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    fn doc(name: &str, from_revit: bool, from_task: bool) -> Document {
        Document { name: name.into(), from_revit, from_task }
    }

    /// By model and room id: the same room id in another model is another room. Numbers come out sorted.
    #[test]
    fn test_pushed_sheets_are_indexed_by_model_and_room() {
        let dir = temp_dir("sheets");
        assert!(index(&dir, "p1").unwrap().is_empty());

        let sheets = vec![
            sheet("2", "R-2", &[("a", "7")]),
            sheet("1", "R-1", &[("a", "7"), ("b", "7")]),
        ];
        crate::sheets::push(&dir, "p1", PushRequest { sheets }).unwrap();
        let found = index(&dir, "p1").unwrap();
        assert_eq!(
            found[&("a".into(), "7".into())].sheets,
            vec![doc("R-1", true, false), doc("R-2", true, false)]
        );
        assert_eq!(found[&("b".into(), "7".into())].sheets, vec![doc("R-1", true, false)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A task counts once a session reported it done, whatever its state became since; a failed attempt and a dry
    /// run count for nothing; a document that also came from Revit carries both.
    #[test]
    fn test_a_done_task_adds_what_it_applied() {
        let ok =
            serde_json::json!([{ "started_at": "", "status": "completed_with_warnings", "sheets": ["R-1", "R-9"] }]);
        let failed = serde_json::json!([{ "started_at": "", "status": "failed", "sheets": ["R-5"] }]);
        let silent = serde_json::json!([{ "started_at": "", "status": "completed" }]);
        let blueprint = serde_json::json!({ "blueprint": { "id": "b1", "name": "Old name", "revision": 1 } });
        let none = serde_json::json!({});
        let names = BTreeMap::from([("b1".to_string(), "Bedroom".to_string())]);

        let mut out = DocumentIndex::new();
        add(&mut out.entry(("a".into(), "7".into())).or_default().sheets, "R-1", Route::Revit);
        add_task(&mut out, &task("create_rls", "7", ok, none.clone()), &names);
        add_task(&mut out, &task("create_rls", "8", failed, none.clone()), &names);
        add_task(&mut out, &task("create_rls", "9", silent.clone(), none), &names);
        add_task(&mut out, &task("populate_room", "7", silent.clone(), blueprint.clone()), &names);
        let mut dry = blueprint;
        dry["dry_run"] = true.into();
        add_task(&mut out, &task("update_room", "6", silent, dry), &names);

        let seven = &out[&("a".to_string(), "7".to_string())];
        assert_eq!(seven.sheets, vec![doc("R-1", true, true), doc("R-9", false, true)]);
        assert_eq!(seven.blueprints, vec![doc("Bedroom", false, true)]);
        assert_eq!(out[&("a".to_string(), "9".to_string())].sheets, vec![doc(UNNUMBERED, false, true)]);
        assert!(!out.contains_key(&("a".to_string(), "8".to_string())));
        assert!(!out.contains_key(&("a".to_string(), "6".to_string())));
    }
}
