//! The ledger: which element of a room each task put there for which blueprint item
//! (`docs/PLAN-blueprint-room-state.md` section 3).
//!
//! **Read from the task records, never stored.** A completed attempt keeps what it wrote (`Attempt::placed`), so the
//! ledger is those lists replayed in the order they finished. A second file would be a second account of the same
//! event, able to disagree with it. A person adopting an element they placed themselves is not a task and will need
//! its own record; nothing here does that yet.
//!
//! **Only an `Add` makes a row.** A move of an element nothing placed leaves it unproven; a move of a ledgered one
//! carries its row to the newer revision. **A populate ends the room's earlier rows**: it runs only on an empty room
//! or by clearing it first. A dismissed task's attempts still count, because its elements are still in the model.

use super::{PlacedOp, Task, TaskKind, TaskState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerRow {
    pub blueprint_id: String,
    pub revision: u32,
    pub item_id: String,
    pub element_id: String,
    pub unique_id: Option<String>,
    /// The last task that wrote the element.
    pub task_id: String,
    /// When the element was first placed (the server's clock, at the report).
    pub placed_at: String,
}

impl LedgerRow {
    /// Whether this row is about the element. `UniqueId` decides when both sides have one: an element id is reused
    /// by another document and by a re-created element, and is the fallback only for a push that carried no `UniqueId`.
    pub fn is_element(&self, element_id: &str, unique_id: Option<&str>) -> bool {
        match (self.unique_id.as_deref(), unique_id) {
            (Some(a), Some(b)) => a == b,
            _ => self.element_id == element_id,
        }
    }
}

/// The live rows of one room of one model.
pub fn ledger(tasks: &[Task], model_id: &str, room_id: &str) -> Vec<LedgerRow> {
    let mut attempts: Vec<_> = tasks
        .iter()
        .filter(|t| t.model_id == model_id && t.room.room_id == room_id)
        .flat_map(|t| t.attempts.iter().map(move |a| (t, a)))
        .filter(|(_, a)| matches!(a.status, Some(TaskState::Completed | TaskState::CompletedWithWarnings)))
        .collect();
    attempts.sort_by(|a, b| a.1.finished_at.cmp(&b.1.finished_at));

    let mut rows: Vec<LedgerRow> = Vec::new();
    for (task, attempt) in attempts {
        if task.kind == TaskKind::PopulateRoom {
            rows.clear();
        }
        let Some(blueprint) = task.blueprint.as_ref() else {
            continue;
        };
        for p in &attempt.placed {
            let at = rows.iter().position(|r| r.is_element(&p.element_id, p.unique_id.as_deref()));
            let placed_at = match (p.op, at) {
                (PlacedOp::Move | PlacedOp::Remove, None) => continue,
                (PlacedOp::Remove, Some(i)) => {
                    rows.remove(i);
                    continue;
                }
                (PlacedOp::Move, Some(i)) => rows.remove(i).placed_at,
                (PlacedOp::Add, at) => {
                    if let Some(i) = at {
                        rows.remove(i);
                    }
                    // The item has one element: an earlier row for it names one that is gone (a person deleted it, or a
                    // session that never saved), and left in place it would read as the item's element still.
                    rows.retain(|r| r.item_id != p.item_id);
                    attempt.finished_at.clone().unwrap_or_default()
                }
            };
            rows.push(LedgerRow {
                blueprint_id: blueprint.id.clone(),
                revision: blueprint.revision,
                item_id: p.item_id.clone(),
                element_id: p.element_id.clone(),
                unique_id: p.unique_id.clone(),
                task_id: task.id.clone(),
                placed_at,
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{Attempt, BlueprintRef, PlacedElement, TaskRoom, SCHEMA_VERSION};

    fn placed(item: &str, element: &str, unique: Option<&str>, op: PlacedOp) -> PlacedElement {
        PlacedElement {
            item_id: item.to_string(),
            element_id: element.to_string(),
            unique_id: unique.map(str::to_string),
            op,
        }
    }

    fn task(id: &str, kind: TaskKind, revision: u32, at: &str, status: TaskState, done: Vec<PlacedElement>) -> Task {
        Task {
            schema_version: SCHEMA_VERSION,
            id: id.to_string(),
            kind,
            state: status,
            model_id: "m".to_string(),
            room: TaskRoom { room_id: "r".to_string(), number: None, name: "WC".to_string() },
            phase: "New".to_string(),
            overwrite_layout: false,
            create_rls: false,
            overwrite_rls: false,
            update_mode: None,
            dry_run: false,
            blueprint: Some(BlueprintRef { id: "b".to_string(), name: "WC".to_string(), revision }),
            library_sheet_id: None,
            items: vec![],
            sheets: vec![],
            rls: None,
            rls_set: None,
            tag_rules: vec![],
            findings: vec![],
            created_at: at.to_string(),
            updated_at: at.to_string(),
            attempts: vec![Attempt {
                started_at: at.to_string(),
                finished_at: Some(at.to_string()),
                status: Some(status),
                messages: vec![],
                sheets: vec![],
                placed: done,
            }],
        }
    }

    use PlacedOp::{Add, Move, Remove};
    use TaskKind::{PopulateRoom, UpdateRoom};
    use TaskState::{Completed, Dismissed, Failed};

    #[test]
    fn test_a_move_carries_a_row_forward_and_never_makes_one() {
        let tasks = [
            task(
                "t2",
                UpdateRoom,
                2,
                "2",
                Completed,
                vec![
                    placed("i1", "10", Some("u10"), Move),
                    placed("i2", "20", Some("u20"), Move),
                ],
            ),
            task("t1", PopulateRoom, 1, "1", Completed, vec![placed("i1", "10", Some("u10"), Add)]),
        ];
        let rows = ledger(&tasks, "m", "r");
        assert_eq!(1, rows.len());
        assert_eq!((2, "t2", "1"), (rows[0].revision, rows[0].task_id.as_str(), rows[0].placed_at.as_str()));
        assert!(ledger(&tasks, "m", "another").is_empty());
    }

    #[test]
    fn test_a_later_populate_ends_the_earlier_rows_and_an_unfinished_one_does_not() {
        let first = task("t1", PopulateRoom, 1, "1", Completed, vec![placed("i1", "10", None, Add)]);
        let failed = task("t2", PopulateRoom, 1, "2", Failed, vec![]);
        assert_eq!(1, ledger(&[first.clone(), failed], "m", "r").len());
        let again = task("t3", PopulateRoom, 1, "3", Completed, vec![placed("i1", "11", None, Add)]);
        let rows = ledger(&[first, again], "m", "r");
        assert_eq!(vec!["11"], rows.iter().map(|r| r.element_id.as_str()).collect::<Vec<_>>());
    }

    #[test]
    fn test_a_dismissed_task_still_counts_what_its_attempt_placed() {
        let mut done = task("t1", PopulateRoom, 1, "1", Completed, vec![placed("i1", "10", None, Add)]);
        done.state = Dismissed;
        assert_eq!(1, ledger(&[done], "m", "r").len());
    }

    #[test]
    fn test_unique_id_decides_and_the_element_id_is_only_the_fallback() {
        let rows = ledger(
            &[task(
                "t1",
                PopulateRoom,
                1,
                "1",
                Completed,
                vec![placed("i1", "10", Some("u10"), Add)],
            )],
            "m",
            "r",
        );
        assert!(rows[0].is_element("99", Some("u10")));
        assert!(!rows[0].is_element("10", Some("other")));
        assert!(rows[0].is_element("10", None));
    }

    #[test]
    fn test_a_removal_ends_the_row_and_a_later_add_of_the_item_starts_another() {
        let populate = task("t1", PopulateRoom, 1, "1", Completed, vec![placed("i1", "10", Some("u10"), Add)]);
        let removed = task("t2", UpdateRoom, 2, "2", Completed, vec![placed("i1", "10", Some("u10"), Remove)]);
        assert!(ledger(&[populate.clone(), removed.clone()], "m", "r").is_empty());
        let again = task("t3", UpdateRoom, 3, "3", Completed, vec![placed("i1", "11", Some("u11"), Add)]);
        let rows = ledger(&[populate, removed, again], "m", "r");
        assert_eq!(vec!["11"], rows.iter().map(|r| r.element_id.as_str()).collect::<Vec<_>>());
    }

    #[test]
    fn test_an_add_of_an_item_replaces_an_earlier_row_for_it_whose_element_is_gone() {
        // A person deleted the element (or a session that never saved was reopened), so nothing removed its row; the
        // add that puts the item back must not leave the old row beside the new one.
        let populate = task(
            "t1",
            PopulateRoom,
            1,
            "1",
            Completed,
            vec![
                placed("i1", "10", Some("u10"), Add),
                placed("i2", "20", Some("u20"), Add),
            ],
        );
        let again = task("t2", UpdateRoom, 2, "2", Completed, vec![placed("i1", "11", Some("u11"), Add)]);
        let rows = ledger(&[populate, again], "m", "r");
        let mut got: Vec<_> = rows.iter().map(|r| (r.item_id.as_str(), r.element_id.as_str())).collect();
        got.sort();
        assert_eq!(vec![("i1", "11"), ("i2", "20")], got);
    }
}
