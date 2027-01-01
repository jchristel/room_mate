use super::*;
use crate::contract::{Loop, Model, Project, Room, RoomPayload, Snapshot, SUPPORTED_SCHEMA, SUPPORTED_WALL_SCHEMA};
use crate::state::ProjectSettings;
use crate::storage::{MemStore, SnapshotKind};
use std::collections::{BTreeMap, HashMap};

fn bundle() -> ProjectSettings {
    ProjectSettings {
        spaces: Default::default(),
        reference: BTreeMap::new(),
        hierarchy: vec![],
        builtin_properties: vec![],
        room_label: vec![],
        milestones: vec![],
        anchor_model: None,
        tag_type_code: None,
        comparison_key: None,
        comparison_properties: vec![],
        areas: Default::default(),
        doors: Default::default(),
        windows: Default::default(),
        ffe: Default::default(),
        hierarchy_exclusions: vec![],
        routing: Default::default(),
        blueprint_audit: Default::default(),
        blueprint_parameters: Default::default(),
        sheet_layout: Default::default(),
    }
}

/// A 10 ft by 10 ft room whose left edge is `x0`.
fn square(id: &str, x0: f64) -> Room {
    Room {
        enclosure: None,
        id: id.to_string(),
        name: id.to_string(),
        level_id: "lvl1".to_string(),
        loops: vec![Loop {
            points: vec![
                Point2D { x: x0, y: 0.0 },
                Point2D { x: x0 + 10.0, y: 0.0 },
                Point2D { x: x0 + 10.0, y: 10.0 },
                Point2D { x: x0, y: 10.0 },
            ],
        }],
        properties: BTreeMap::new(),
    }
}

/// A wall footprint: boxes `(x0, y0, x1, y1)` in feet, as one record's pieces, with its measured heights in feet above its
/// level (`None` for a wall pushed before they were measured).
fn wall(id: &str, boxes: &[(f64, f64, f64, f64)], heights: Option<(f64, f64, f64)>) -> serde_json::Value {
    let polygons: Vec<_> = boxes
        .iter()
        .map(|&(x0, y0, x1, y1)| {
            serde_json::json!({ "loops": [{ "points": [
                { "x": x0, "y": y0 }, { "x": x1, "y": y0 }, { "x": x1, "y": y1 }, { "x": x0, "y": y1 }
            ] }] })
        })
        .collect();
    let mut v = serde_json::json!({ "id": id, "level_id": "lvl1", "polygons": polygons });
    if let Some((base, top_min, top_max)) = heights {
        v["z_base"] = base.into();
        v["z_top_min"] = top_min.into();
        v["z_top_max"] = top_max.into();
    }
    v
}

/// Three rooms a | b | c in a row, 10 ft square, with the walls given.
fn state(walls: Vec<serde_json::Value>) -> AppState {
    let state = AppState::new(Box::new(MemStore::new()), HashMap::from([("p1".to_string(), bundle())]), None);
    state
        .set_snapshot(RoomPayload {
            schema_version: SUPPORTED_SCHEMA,
            project: Project { id: "p1".into(), name: "P".into() },
            model: Model { id: "m1".into(), name: "M".into(), source: "revit".into() },
            snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".into() },
            phase: Some("New Construction".into()),
            model_to_shared: None,
            room_boundary: Some(crate::contract::RoomBoundary::Centreline),
            levels: vec![Level { id: "lvl1".into(), name: "Level 1".into(), elevation: 0.0 }],
            rooms: vec![square("a", 0.0), square("b", 10.0), square("c", 20.0)],
        })
        .unwrap();
    let payload: WallPayload = serde_json::from_value(serde_json::json!({
        "schema_version": SUPPORTED_WALL_SCHEMA,
        "project": { "id": "p1", "name": "P" },
        "model": { "id": "m1", "name": "M", "source": "revit" },
        "snapshot": { "taken_at": "2026-01-01T00:00:00Z" },
        "phase": "New Construction",
        "levels": [{ "id": "lvl1", "name": "Level 1", "elevation": 0.0 }],
        "walls": walls,
    }))
    .unwrap();
    state.set_element_snapshot(SnapshotKind::Walls, &payload).unwrap();
    state
}

fn look(state: &AppState, height_mm: f64, range_mm: f64) -> FieldOfView {
    let e = eye("a", Some("m1"), Some(5.0), Some(5.0)).unwrap();
    assemble_field_of_view(
        state,
        "p1",
        &FovScope::default(),
        &e,
        &params(Some(height_mm), Some(range_mm), Some(720), None).unwrap(),
    )
    .unwrap()
    .expect("rooms were pushed")
}

fn seen(result: &FieldOfView, room: &str) -> f64 {
    result.rooms.iter().find(|r| r.room.room_id == room).map_or(0.0, |r| r.visible_fraction)
}

/// The partition between a and b has a doorway (a gap at y 4..6); the one between b and c is solid. Full height walls.
fn partitions(heights: Option<(f64, f64, f64)>) -> Vec<serde_json::Value> {
    vec![
        wall("ab", &[(9.9, 0.0, 10.1, 4.0), (9.9, 6.0, 10.1, 10.0)], heights),
        wall("bc", &[(19.9, 0.0, 20.1, 10.0)], heights),
    ]
}

const TALL: Option<(f64, f64, f64)> = Some((0.0, 9.0, 9.0));

#[test]
fn test_a_doorway_shows_a_slice_of_the_next_room_and_a_solid_wall_hides_the_one_beyond() {
    let r = look(&state(partitions(TALL)), 1_700.0, 30_000.0);
    assert!(seen(&r, "a") > 0.99, "the eye's own room is seen whole: {}", seen(&r, "a"));
    let b = seen(&r, "b");
    assert!(b > 0.02 && b < 0.4, "only what the doorway frames of b: {b}");
    assert_eq!(seen(&r, "c"), 0.0, "c is behind a solid wall");
    assert!(r.blockers.iter().any(|b| b.wall_id == "ab") && r.blockers.iter().any(|b| b.wall_id == "bc"));
    assert!(r.walls_pushed && r.walls_without_heights == 0 && r.walls_blocking == 2);
}

#[test]
fn test_a_wall_lower_than_the_eye_hides_nothing() {
    // The b-c partition is a 3 ft (914 mm) wall: a 1.7 m eye sees over it. The a-b one stays full height.
    let mut walls = partitions(TALL);
    walls[1] = wall("bc", &[(19.9, 0.0, 20.1, 10.0)], Some((0.0, 3.0, 3.0)));
    let r = look(&state(walls), 1_700.0, 30_000.0);
    assert!(seen(&r, "c") > 0.0, "c is seen over the low wall");
    assert!(r.blockers.iter().all(|b| b.wall_id != "bc"));
    // ...and a seated eye at 800 mm does not see over it.
    let seated = look(
        &state({
            let mut w = partitions(TALL);
            w[1] = wall("bc", &[(19.9, 0.0, 20.1, 10.0)], Some((0.0, 3.0, 3.0)));
            w
        }),
        800.0,
        30_000.0,
    );
    assert_eq!(seen(&seated, "c"), 0.0);
}

#[test]
fn test_a_wall_whose_top_crosses_the_eye_blocks_and_says_it_is_uncertain() {
    // top 4 ft (1219 mm) at one end and 9 ft at the other: a 1.7 m eye is between the two.
    let mut walls = partitions(TALL);
    walls[1] = wall("bc", &[(19.9, 0.0, 20.1, 10.0)], Some((0.0, 4.0, 9.0)));
    let r = look(&state(walls), 1_700.0, 30_000.0);
    assert_eq!(seen(&r, "c"), 0.0);
    assert!(r.blockers.iter().find(|b| b.wall_id == "bc").unwrap().uncertain);
}

#[test]
fn test_a_wall_without_heights_blocks_on_the_eyes_storey_and_is_counted() {
    let r = look(&state(partitions(None)), 1_700.0, 30_000.0);
    assert_eq!(seen(&r, "c"), 0.0);
    assert_eq!(r.walls_without_heights, 2);
    assert!(r.note.as_deref().unwrap().contains("without heights"));
    assert!(r.limits.contains("not modelled"));
}

#[test]
fn test_the_range_cuts_the_view_and_no_walls_is_a_circle_that_says_so() {
    let r = look(&state(vec![]), 1_700.0, 4_000.0);
    assert!(r.farthest_mm <= 4_000.5 && r.nearest_mm >= 3_999.0);
    assert_eq!(r.open_rays, 720);
    assert!(r.note.is_none(), "walls were pushed (an empty list), so there is nothing to say");
}

#[test]
fn test_the_numbers_and_the_eye_are_checked() {
    assert!(params(None, None, None, None).is_ok());
    assert!(params(Some(-1.0), None, None, None).is_err());
    assert!(params(None, Some(0.0), None, None).is_err());
    assert!(params(None, None, Some(10), None).is_err());
    assert!(eye(" ", None, None, None).is_err());
    assert!(eye("a", None, Some(1.0), None).is_err(), "both coordinates or neither");
    let outside = eye("a", Some("m1"), Some(50.0), Some(50.0)).unwrap();
    let err = assemble_field_of_view(
        &state(vec![]),
        "p1",
        &FovScope::default(),
        &outside,
        &params(None, Some(5_000.0), Some(90), None).unwrap(),
    );
    assert!(matches!(err, Err(ServiceError::Invalid(_))));
}

#[test]
fn test_a_ray_meets_the_nearest_edge_and_misses_a_parallel_or_a_short_one() {
    let o = (0.0, 0.0);
    assert_eq!(hit(o, (1.0, 0.0), (5.0, -1.0), (5.0, 1.0)), Some(5.0));
    assert_eq!(hit(o, (1.0, 0.0), (5.0, 1.0), (5.0, 2.0)), None, "the edge is above the ray");
    assert_eq!(hit(o, (1.0, 0.0), (0.0, 1.0), (10.0, 1.0)), None, "parallel");
    assert_eq!(hit(o, (-1.0, 0.0), (5.0, -1.0), (5.0, 1.0)), None, "behind the eye");
}

#[test]
fn test_a_door_in_a_solid_wall_lets_the_view_through_it() {
    use crate::contract::{DoorPayload, Opening, SUPPORTED_DOOR_SCHEMA};
    // The a-b partition has no gap in its footprint; a door sits at y 4..6, as House A's interior doors do.
    let walls = vec![
        wall("ab", &[(9.9, 0.0, 10.1, 10.0)], TALL),
        wall("bc", &[(19.9, 0.0, 20.1, 10.0)], TALL),
    ];
    let st = state(walls);
    let before = seen(&look(&st, 1_700.0, 30_000.0), "b");
    assert_eq!(before, 0.0);
    st.set_door_snapshot(DoorPayload {
        schema_version: SUPPORTED_DOOR_SCHEMA,
        project: Project { id: "p1".into(), name: "P".into() },
        model: Model { id: "m1".into(), name: "M".into(), source: "revit".into() },
        snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".into() },
        phase: Some("New Construction".into()),
        model_to_shared: None,
        levels: vec![],
        doors: vec![Opening {
            id: "d1".to_string(),
            level_id: "lvl1".to_string(),
            loops: vec![Loop {
                points: vec![
                    Point2D { x: 9.8, y: 4.0 },
                    Point2D { x: 10.2, y: 4.0 },
                    Point2D { x: 10.2, y: 6.0 },
                    Point2D { x: 9.8, y: 6.0 },
                ],
            }],
            from_room: Some("a".to_string()),
            to_room: Some("b".to_string()),
            insertion_point: None,
            through_wall_normal: None,
            sub_components: Vec::new(),
            type_id: "t1".to_string(),
            type_name: "Single".to_string(),
            properties: Default::default(),
            type_properties: Default::default(),
        }],
    })
    .unwrap();
    let after = look(&st, 1_700.0, 30_000.0);
    assert!(seen(&after, "b") > 0.02, "the doorway shows b: {}", seen(&after, "b"));
    assert_eq!(seen(&after, "c"), 0.0, "and the solid wall beyond still hides c");
}

#[test]
fn test_closed_doors_are_the_wall_they_sit_in() {
    // The same state as the open-door test, asked with the doors shut: b stays hidden.
    use crate::contract::{DoorPayload, Opening, SUPPORTED_DOOR_SCHEMA};
    let st = state(vec![wall("ab", &[(9.9, 0.0, 10.1, 10.0)], TALL)]);
    let door = Opening {
        id: "d1".to_string(),
        level_id: "lvl1".to_string(),
        loops: vec![Loop {
            points: vec![
                Point2D { x: 9.8, y: 4.0 },
                Point2D { x: 10.2, y: 4.0 },
                Point2D { x: 10.2, y: 6.0 },
                Point2D { x: 9.8, y: 6.0 },
            ],
        }],
        from_room: Some("a".to_string()),
        to_room: Some("b".to_string()),
        insertion_point: None,
        through_wall_normal: None,
        sub_components: Vec::new(),
        type_id: "t1".to_string(),
        type_name: "Single".to_string(),
        properties: Default::default(),
        type_properties: Default::default(),
    };
    st.set_door_snapshot(DoorPayload {
        schema_version: SUPPORTED_DOOR_SCHEMA,
        project: Project { id: "p1".into(), name: "P".into() },
        model: Model { id: "m1".into(), name: "M".into(), source: "revit".into() },
        snapshot: Snapshot { taken_at: "2026-01-01T00:00:00Z".into() },
        phase: Some("New Construction".into()),
        model_to_shared: None,
        levels: vec![Level { id: "lvl1".into(), name: "Level 1".into(), elevation: 0.0 }],
        doors: vec![door],
    })
    .unwrap();
    let e = eye("a", Some("m1"), Some(5.0), Some(5.0)).unwrap();
    let ask = |open| {
        let look = params(None, None, Some(720), Some(open)).unwrap();
        assemble_field_of_view(&st, "p1", &FovScope::default(), &e, &look).unwrap().unwrap()
    };
    assert!(seen(&ask(true), "b") > 0.02);
    let shut = ask(false);
    assert_eq!(seen(&shut, "b"), 0.0);
    assert!(!shut.doors_open);
}
