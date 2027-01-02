//! Which blueprint is placed in which room: the record behind the assign view.
//!
//! **A reference and a choice, never a result.** An assignment names the blueprint, the
//! revision it pins, the room, and the edge mapping a person settled on (a cyclic shift, or
//! their own list). The placements are NOT stored: they are the resolver's answer from the
//! pinned revision and the room as it stands today, worked out on every read, so a room that
//! moves is followed and nothing stored can disagree with the model
//! (`docs/PLAN-blueprints.md`, decision 1).
//!
//! **One assignment per room.** A room has one layout at a time, so assigning a room again
//! replaces its assignment (same id, new blueprint, revision or mapping) rather than adding a
//! second that would have to be argued with.
//!
//! **The revision is pinned**, so a blueprint edited later changes nothing here until a person
//! re-assigns; a read says `newer_revision` when the blueprint has moved on. Nothing is
//! validated against the model on save: authored data outlives the geometry it names, and a
//! room that has gone is a reported state on the read.
//!
//! One JSON file per assignment under `<projects_dir>/assignments/<project>/<id>.json`, apart
//! from `blueprints/` because the blueprint listing reads every `*.json` it finds there.
//! Written as the others are: temp, then rename, a copy of the file replaced under `.backups/`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::blueprints::{self, BlueprintError};
use crate::state::is_path_safe_component;

mod clean;
mod model;
pub use clean::*;
pub use model::*;

pub const SCHEMA_VERSION: u32 = 1;
const MAX_ASSIGNMENTS_PER_PROJECT: usize = 20_000;
const MAX_EDGES: usize = 2_000;
const MAX_NOTE_CHARS: usize = 2_000;
const MAX_OVERRIDES: usize = 2_000;
const MAX_ADDITIONS: usize = 200;
/// An addition's recipe is a distance along and into a room; past this it is not a place in any room (mm).
pub const MAX_ADDITION_MM: i32 = 100_000;
/// What every addition's id begins with. An element id is a number, so an addition can never collide with a
/// blueprint item.
pub const ADDITION_PREFIX: &str = "add-";
/// A nudge further than this is a different place, not a nudge (mm).
pub const MAX_NUDGE_MM: i32 = 20_000;

static SAVE_LOCK: Mutex<()> = Mutex::new(());
static COUNTER: AtomicU64 = AtomicU64::new(0);

fn bad<T>(msg: String) -> Result<T, BlueprintError> {
    Err(BlueprintError::Invalid(msg))
}

fn internal<E: Into<anyhow::Error>>(e: E) -> BlueprintError {
    BlueprintError::Internal(e.into())
}

fn project_dir(projects_dir: &Path, project: &str) -> Result<PathBuf, BlueprintError> {
    if !is_path_safe_component(project) {
        return bad(format!("project id {project:?} cannot be a file name"));
    }
    Ok(projects_dir.join("assignments").join(project))
}

fn path_of(projects_dir: &Path, project: &str, id: &str) -> Result<PathBuf, BlueprintError> {
    if !is_path_safe_component(id) {
        return bad(format!("assignment id {id:?} cannot be a file name"));
    }
    Ok(project_dir(projects_dir, project)?.join(format!("{id}.json")))
}

fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

fn read(path: &Path) -> Result<Assignment, BlueprintError> {
    let bytes = std::fs::read(path).map_err(internal)?;
    serde_json::from_slice(&bytes)
        .map_err(|e| BlueprintError::Internal(anyhow::anyhow!("{} is not an assignment: {e}", path.display())))
}

/// Every assignment of the project, by room name. A file that cannot be read is an error and
/// not a gap, as for blueprints.
pub fn list_raw(projects_dir: &Path, project: &str) -> Result<Vec<Assignment>, BlueprintError> {
    let dir = project_dir(projects_dir, project)?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(internal(e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry.map_err(internal)?.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        out.push(read(&path)?);
    }
    out.sort_by(|a, b| a.room_name.to_lowercase().cmp(&b.room_name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

/// The assignments with where each stands against its blueprint, for the list read.
///
/// **A row names its blueprint and says whether it has moved on, and that is all it asks of it**, so a blueprint is read
/// through `blueprints::head` (not built whole), and once per list however many rooms were given it. On House A the list
/// parsed a whole blueprint, every revision included, for each of 7 assignments, 93 ms on a debug build to answer 2 KB.
pub fn list(projects_dir: &Path, project: &str) -> Result<Vec<AssignmentRow>, BlueprintError> {
    let mut heads: std::collections::HashMap<String, Option<blueprints::BlueprintHead>> =
        std::collections::HashMap::new();
    list_raw(projects_dir, project)?
        .into_iter()
        .map(|assignment| {
            let blueprint = match heads.entry(assignment.blueprint_id.clone()) {
                std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                std::collections::hash_map::Entry::Vacant(e) => e
                    .insert(match blueprints::head(projects_dir, project, &assignment.blueprint_id) {
                        Ok(h) => Some(h),
                        Err(BlueprintError::NotFound(_)) => None,
                        Err(e) => return Err(e),
                    })
                    .clone(),
            };
            Ok(AssignmentRow {
                blueprint_name: blueprint.as_ref().map(|b| b.name.clone()),
                current_revision: blueprint.as_ref().map(|b| b.current_revision),
                newer_revision: blueprint.as_ref().is_some_and(|b| b.current_revision > assignment.revision),
                blueprint_missing: blueprint.is_none(),
                assignment,
            })
        })
        .collect()
}

/// A new blueprint's own source room takes it as its assignment, **but only a room with no assignment**: a room holds one, and
/// assigning another would silently replace the one it has. The current revision, the best-fit mapping, no overrides.
/// `Ok(None)` when there was nothing to do (no source room, the room already has an assignment, the blueprint is not in use).
pub fn assign_source_room_if_free(
    projects_dir: &Path,
    project: &str,
    blueprint: &crate::blueprints::Blueprint,
) -> Result<Option<Assignment>, BlueprintError> {
    let Some(source) = blueprint.source.as_ref().filter(|_| blueprint.in_use) else {
        return Ok(None);
    };
    let room = RoomKey { model_id: source.model_id.clone(), room_id: source.room_id.clone() };
    if list_raw(projects_dir, project)?.iter().any(|a| a.room == room) {
        return Ok(None);
    }
    assign(
        projects_dir,
        project,
        AssignRequest {
            blueprint_id: blueprint.id.clone(),
            revision: None,
            room,
            room_name: source.room_name.clone(),
            mapping: Mapping::default(),
            overrides: None,
            additions: None,
            note: None,
        },
    )
    .map(Some)
}

/// Assign a blueprint to a room, replacing the room's existing assignment if it has one.
pub fn assign(projects_dir: &Path, project: &str, request: AssignRequest) -> Result<Assignment, BlueprintError> {
    if request.room.room_id.trim().is_empty() || request.room.model_id.trim().is_empty() {
        return bad("an assignment needs a room and its model".to_string());
    }
    let mapping = clean_mapping(request.mapping)?;
    let overrides = request.overrides.map(clean_overrides).transpose()?;
    let additions = request.additions.map(clean_additions).transpose()?;
    let note = request.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > MAX_NOTE_CHARS) {
        return bad(format!("a note is at most {MAX_NOTE_CHARS} characters"));
    }
    let blueprint = blueprints::load(projects_dir, project, &request.blueprint_id)?;
    if !blueprint.in_use {
        return bad(format!("blueprint {:?} is not in use, so it takes no new assignment", blueprint.name));
    }
    let revision = request.revision.unwrap_or(blueprint.current_revision);
    let Some(pinned) = blueprint.revision(revision) else {
        return Err(BlueprintError::NotFound(format!("the blueprint has no revision {revision}")));
    };
    // Made against the revision being pinned now. The ones KEPT from the room's existing assignment (`None` below)
    // keep the base they were made with, which is how a new revision's moved recipe shows up as stale.
    let overrides = overrides.map(|o| stamp_bases(o, &pinned.content.items));
    let _guard = SAVE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let existing = list_raw(projects_dir, project)?;
    let replaced = existing.iter().find(|a| a.room == request.room);
    if replaced.is_none() && existing.len() >= MAX_ASSIGNMENTS_PER_PROJECT {
        return bad(format!("a project holds at most {MAX_ASSIGNMENTS_PER_PROJECT} assignments"));
    }
    let id = match replaced {
        Some(a) => a.id.clone(),
        None => new_id(&project_dir(projects_dir, project)?),
    };
    let assignment = Assignment {
        schema_version: SCHEMA_VERSION,
        id,
        blueprint_id: blueprint.id.clone(),
        revision,
        room: request.room,
        room_name: request.room_name,
        mapping,
        overrides: match overrides {
            Some(o) => o,
            None => replaced.map(|a| a.overrides.clone()).unwrap_or_default(),
        },
        additions: match additions {
            Some(a) => a,
            None => replaced.map(|a| a.additions.clone()).unwrap_or_default(),
        },
        note,
        taken_at: now(),
    };
    write(projects_dir, project, &assignment)?;
    Ok(assignment)
}

pub fn delete(projects_dir: &Path, project: &str, id: &str) -> Result<(), BlueprintError> {
    let path = path_of(projects_dir, project, id)?;
    let _guard = SAVE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !path.exists() {
        return Err(BlueprintError::NotFound(format!("no assignment {id:?} in project {project:?}")));
    }
    let stem = format!("assignment-{project}-{id}");
    crate::backups::back_up(projects_dir, &stem, "json", &path).map_err(BlueprintError::Internal)?;
    std::fs::remove_file(&path).map_err(internal)?;
    crate::backups::prune(projects_dir, &stem, "json");
    Ok(())
}

fn new_id(dir: &Path) -> String {
    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let stamp = chrono::Utc::now().timestamp_micros();
        let id = format!("a{stamp:x}{n:x}");
        if !dir.join(format!("{id}.json")).exists() {
            return id;
        }
    }
}

fn write(projects_dir: &Path, project: &str, assignment: &Assignment) -> Result<(), BlueprintError> {
    let path = path_of(projects_dir, project, &assignment.id)?;
    let dir = path.parent().expect("an assignment path always has a parent");
    std::fs::create_dir_all(dir).map_err(internal)?;
    let json = serde_json::to_vec_pretty(assignment).map_err(internal)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, &json).map_err(internal)?;
    let stem = format!("assignment-{project}-{}", assignment.id);
    if path.exists()
        && let Err(e) = crate::backups::back_up(projects_dir, &stem, "json", &path)
    {
        std::fs::remove_file(&temp).ok();
        return Err(BlueprintError::Internal(e));
    }
    std::fs::rename(&temp, &path).map_err(internal)?;
    crate::backups::prune(projects_dir, &stem, "json");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprints::CreateRequest;
    use crate::service::blueprint_model::{Outline, Point, RevisionContent};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("roommate-assignments-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn content() -> RevisionContent {
        let p = |x, y| Point { x, y };
        let ring = vec![
            p(-1000.0, -1000.0),
            p(1000.0, -1000.0),
            p(1000.0, 1000.0),
            p(-1000.0, 1000.0),
        ];
        RevisionContent {
            outline: Outline { coarse: ring.clone(), fine: ring },
            items: vec![],
            doors: vec![],
        }
    }

    fn blueprint(dir: &Path, name: &str) -> String {
        blueprints::create(
            dir,
            "p",
            CreateRequest {
                name: name.to_string(),
                note: None,
                source: None,
                bundle: None,
                content: content(),
            },
        )
        .unwrap()
        .id
    }

    fn request(blueprint_id: &str, room: &str) -> AssignRequest {
        AssignRequest {
            blueprint_id: blueprint_id.to_string(),
            revision: None,
            room: RoomKey { model_id: "m".to_string(), room_id: room.to_string() },
            room_name: format!("Room {room}"),
            mapping: Mapping::default(),
            overrides: None,
            additions: None,
            note: None,
        }
    }

    /// A blueprint holding one item, so an override has something to have been made against.
    fn blueprint_with_a_guard(dir: &Path) -> (String, String) {
        use crate::service::blueprint_capture::{capture, SourceItem};
        let ring = vec![(0.0, 0.0), (4000.0, 0.0), (4000.0, 3000.0), (0.0, 3000.0)];
        let guard = SourceItem {
            id: "guard".to_string(),
            family_name: None,
            type_name: "Corner guard".to_string(),
            category: "Generic Models".to_string(),
            footprint: vec![(100.0, 100.0), (300.0, 100.0), (300.0, 300.0), (100.0, 300.0)],
            facing: Some((1.0, 0.0)),
            insertion: None,
            nested: false,
            hosting: None,
            kit: None,
            mirrored: None,
            curve: None,
            line_height_mm: None,
            height_mm: None,
            properties: vec![],
            type_properties: vec![],
        };
        let content = capture(&ring, vec![guard]).unwrap().content;
        let hash = content.items[0].recipe_hash();
        let id = blueprints::create(
            dir,
            "p",
            CreateRequest { name: "G".to_string(), note: None, source: None, bundle: None, content },
        )
        .unwrap()
        .id;
        (id, hash)
    }

    fn nudge_of(item: &str) -> ItemOverride {
        ItemOverride { item_id: item.to_string(), along_mm: 40, ..Default::default() }
    }

    #[test]
    fn test_an_override_is_stamped_with_the_recipe_it_was_made_against_and_keeps_that_when_kept() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let (bp, hash) = blueprint_with_a_guard(&tmp);
        let mut req = request(&bp, "r1");
        req.overrides = Some(vec![nudge_of("guard"), nudge_of("ghost")]);
        let made = assign(&tmp, "p", req).unwrap();
        let by = |id: &str| made.overrides.iter().find(|o| o.item_id == id).unwrap();
        assert_eq!(by("guard").base.as_deref(), Some(hash.as_str()), "stamped by the server, not the client");
        assert_eq!(
            by("ghost").base,
            None,
            "an item the revision does not have has nothing to have been made against"
        );

        // A client that sends it back with its base keeps it; one that sends none is stamped afresh.
        let mut again = request(&bp, "r1");
        again.overrides = Some(vec![ItemOverride { base: Some("old".into()), ..nudge_of("guard") }]);
        assert_eq!(
            assign(&tmp, "p", again).unwrap().overrides[0].base.as_deref(),
            Some("old"),
            "a base is never overwritten"
        );
        // Assigning again WITHOUT overrides keeps the room's, base and all: how a new revision shows a stale one.
        assert_eq!(assign(&tmp, "p", request(&bp, "r1")).unwrap().overrides[0].base.as_deref(), Some("old"));
    }

    #[test]
    fn test_additions_are_kept_cleaned_and_survive_assigning_again_without_them() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let (bp, _) = blueprint_with_a_guard(&tmp);
        let one = |id: &str| ItemAddition {
            id: id.to_string(),
            clone_of: "guard".to_string(),
            edge: 1,
            along_mm: 0,
            off_mm: 150,
            facing_deg: 0,
        };
        let mut req = request(&bp, "r1");
        req.additions = Some(vec![one("add-1")]);
        assert_eq!(assign(&tmp, "p", req).unwrap().additions, vec![one("add-1")]);
        assert_eq!(
            assign(&tmp, "p", request(&bp, "r1")).unwrap().additions.len(),
            1,
            "a client that knows nothing of them keeps them"
        );
        let mut clear = request(&bp, "r1");
        clear.additions = Some(vec![]);
        assert!(assign(&tmp, "p", clear).unwrap().additions.is_empty(), "an empty list clears them");

        for (bad, why) in [
            (vec![one("guard-2")], "an id that does not begin add-"),
            (vec![one("add-")], "an id that is only the prefix"),
            (vec![one("add-1"), one("add-1")], "two with one id"),
            (vec![ItemAddition { clone_of: " ".to_string(), ..one("add-1") }], "no item to copy"),
            (
                vec![ItemAddition { off_mm: 200_000, ..one("add-1") }],
                "a distance that is not a place in a room",
            ),
            (vec![ItemAddition { facing_deg: 400, ..one("add-1") }], "a facing past a full turn"),
        ] {
            let mut req = request(&bp, "r2");
            req.additions = Some(bad);
            assert!(assign(&tmp, "p", req).is_err(), "{why} is refused");
        }
    }

    #[test]
    fn test_assigning_a_room_again_replaces_its_assignment_and_keeps_its_id() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let (a, b) = (blueprint(&tmp, "A"), blueprint(&tmp, "B"));
        let first = assign(&tmp, "p", request(&a, "r1")).unwrap();
        let again = assign(&tmp, "p", request(&b, "r1")).unwrap();
        assert_eq!(first.id, again.id);
        assert_eq!(list_raw(&tmp, "p").unwrap().len(), 1);
        assert_eq!(list_raw(&tmp, "p").unwrap()[0].blueprint_id, b);
        assign(&tmp, "p", request(&a, "r2")).unwrap();
        assert_eq!(list_raw(&tmp, "p").unwrap().len(), 2);
    }

    #[test]
    fn test_the_pinned_revision_stays_put_and_the_read_says_a_newer_one_exists() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let made = assign(&tmp, "p", request(&a, "r1")).unwrap();
        assert_eq!(made.revision, 1);
        let loaded = blueprints::load(&tmp, "p", &a).unwrap();
        blueprints::add_revision(
            &tmp,
            "p",
            &a,
            blueprints::AddRevisionRequest {
                base: loaded.taken_at,
                note: None,
                content: content(),
                make_current: true,
            },
        )
        .unwrap();
        let rows = list(&tmp, "p").unwrap();
        assert_eq!(rows[0].assignment.revision, 1);
        assert!(rows[0].newer_revision);
        assert_eq!(rows[0].current_revision, Some(2));
    }

    #[test]
    fn test_a_deleted_blueprint_is_a_reported_state_not_a_failed_read() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        assign(&tmp, "p", request(&a, "r1")).unwrap();
        blueprints::remove_for_test(&tmp, "p", &a);
        let rows = list(&tmp, "p").unwrap();
        assert!(rows[0].blueprint_missing && rows[0].blueprint_name.is_none() && !rows[0].newer_revision);
    }

    /// Several rooms on one blueprint, one on a blueprint that is gone: each row says what the blueprint's own file says, a
    /// missing one is a reported state and a corrupt one is an error, as `blueprints::load` would have said.
    #[test]
    fn test_the_list_names_each_blueprint_once_whatever_its_state() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let b = blueprint(&tmp, "B");
        for room in ["r1", "r2", "r3"] {
            assign(&tmp, "p", request(&a, room)).unwrap();
        }
        assign(&tmp, "p", request(&b, "r4")).unwrap();
        blueprints::remove_for_test(&tmp, "p", &b);
        let rows = list(&tmp, "p").unwrap();
        assert_eq!(rows.len(), 4);
        for row in &rows {
            let on_a = row.assignment.blueprint_id == a;
            assert_eq!(row.blueprint_missing, !on_a);
            assert_eq!(row.blueprint_name.as_deref(), on_a.then_some("A"));
            assert_eq!(row.current_revision, on_a.then_some(1));
        }

        std::fs::write(tmp.join("blueprints").join("p").join(format!("{a}.json")), b"{\"name\": 3").unwrap();
        assert!(matches!(list(&tmp, "p"), Err(BlueprintError::Internal(_))), "a corrupt file is not a gap");
    }

    #[test]
    fn test_a_mapping_is_a_shift_or_an_edge_map_and_an_unknown_blueprint_or_revision_is_refused() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let mut both = request(&a, "r1");
        both.mapping = Mapping { shift: Some(1), edge_map: Some(vec![0, 1, 2, 3]), frame: None };
        assert!(matches!(assign(&tmp, "p", both), Err(BlueprintError::Invalid(_))));
        assert!(matches!(assign(&tmp, "p", request("nope", "r1")), Err(BlueprintError::NotFound(_))));
        let mut late = request(&a, "r1");
        late.revision = Some(9);
        assert!(matches!(assign(&tmp, "p", late), Err(BlueprintError::NotFound(_))));
    }

    #[test]
    fn test_delete_removes_the_assignment_and_a_second_delete_is_not_found() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let made = assign(&tmp, "p", request(&a, "r1")).unwrap();
        delete(&tmp, "p", &made.id).unwrap();
        assert!(list_raw(&tmp, "p").unwrap().is_empty());
        assert!(matches!(delete(&tmp, "p", &made.id), Err(BlueprintError::NotFound(_))));
    }

    fn nudge(id: &str, dx: i32) -> ItemOverride {
        ItemOverride { item_id: id.to_string(), dx_mm: dx, ..Default::default() }
    }

    #[test]
    fn test_overrides_are_kept_one_per_item_and_a_noop_is_dropped() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let mut req = request(&a, "r1");
        req.overrides = Some(vec![nudge("bed", 50), nudge("chair", 0)]);
        let made = assign(&tmp, "p", req).unwrap();
        assert_eq!(made.overrides, vec![nudge("bed", 50)], "a no-op change is not kept");

        let mut twice = request(&a, "r2");
        twice.overrides = Some(vec![nudge("bed", 1), nudge("bed", 2)]);
        assert!(
            matches!(assign(&tmp, "p", twice), Err(BlueprintError::Invalid(_))),
            "an item has one override"
        );

        let mut far = request(&a, "r3");
        far.overrides = Some(vec![nudge("bed", MAX_NUDGE_MM + 1)]);
        assert!(matches!(assign(&tmp, "p", far), Err(BlueprintError::Invalid(_))));
    }

    #[test]
    fn test_assigning_again_without_overrides_keeps_them_and_an_empty_list_clears_them() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let mut first = request(&a, "r1");
        first.overrides = Some(vec![nudge("bed", 50)]);
        assign(&tmp, "p", first).unwrap();

        let kept = assign(&tmp, "p", request(&a, "r1")).unwrap();
        assert_eq!(
            kept.overrides,
            vec![nudge("bed", 50)],
            "a client that does not send them must not clear them"
        );

        let mut clear = request(&a, "r1");
        clear.overrides = Some(Vec::new());
        assert!(assign(&tmp, "p", clear).unwrap().overrides.is_empty());
    }

    #[test]
    fn test_a_box_is_kept_checked_and_exclusive_of_the_other_mappings() {
        let tmp = temp_dir(&format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        let a = blueprint(&tmp, "A");
        let boxed = Frame { dx_mm: 120.0, dy_mm: -40.0, rotate_deg: 270.0, sx: 1.2, sy: 0.9 };

        let mut req = request(&a, "r1");
        req.mapping = Mapping { frame: Some(boxed), ..Mapping::default() };
        let made = assign(&tmp, "p", req).unwrap();
        let kept = made.mapping.frame.expect("the box is kept");
        assert!((kept.rotate_deg + 90.0).abs() < 1e-9, "a turn is wrapped: {}", kept.rotate_deg);
        assert_eq!(list_raw(&tmp, "p").unwrap()[0].mapping.frame, Some(kept), "and it reads back");

        let mut both = request(&a, "r2");
        both.mapping = Mapping { frame: Some(boxed), shift: Some(1), edge_map: None };
        assert!(
            matches!(assign(&tmp, "p", both), Err(BlueprintError::Invalid(_))),
            "a box and a shift are two answers"
        );

        let mut wild = request(&a, "r3");
        wild.mapping = Mapping { frame: Some(Frame { sx: 9.0, ..boxed }), ..Mapping::default() };
        assert!(matches!(assign(&tmp, "p", wild), Err(BlueprintError::Invalid(_))));
    }

    #[test]
    fn test_a_new_blueprints_source_room_is_assigned_only_when_it_has_no_assignment() {
        use crate::blueprints::SourceRoom;
        let dir = temp_dir("source-assign");
        let make = |name: &str, room: &str| {
            blueprints::create(
                &dir,
                "p",
                CreateRequest {
                    name: name.to_string(),
                    note: None,
                    source: Some(SourceRoom { model_id: "m".into(), room_id: room.into(), room_name: "Bath".into() }),
                    bundle: None,
                    content: content(),
                },
            )
            .unwrap()
        };
        let first = make("one", "r1");
        let made = assign_source_room_if_free(&dir, "p", &first).unwrap().expect("a free room is assigned");
        assert_eq!(
            (made.blueprint_id.as_str(), made.revision, made.room.room_id.as_str()),
            (first.id.as_str(), 1, "r1")
        );
        // another blueprint from the same room does not take the room from the first
        let second = make("two", "r1");
        assert!(assign_source_room_if_free(&dir, "p", &second).unwrap().is_none());
        let rows = list_raw(&dir, "p").unwrap();
        assert_eq!((rows.len(), rows[0].blueprint_id.as_str()), (1, first.id.as_str()));
        // a blueprint with no source room has nothing to assign
        let loose = blueprints::create(
            &dir,
            "p",
            CreateRequest { name: "loose".into(), note: None, source: None, bundle: None, content: content() },
        )
        .unwrap();
        assert!(assign_source_room_if_free(&dir, "p", &loose).unwrap().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
