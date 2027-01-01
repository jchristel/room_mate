//! Working a set of adjacent rooms into a plan: qualifying the rooms, describing the set as one room for matching, ranking sheets,
//! the views of each room and the fallback crop. The request and response types, and the preview itself, are in `mod.rs`.

use super::*;
use crate::service::task_build::base_offset_mm;

/// Each asked-for room qualified to its one model, once each; an unknown or ambiguous id, and rooms in several models,
/// are findings. `None` when no room is left.
pub(super) fn qualify_all(
    rooms_read: &crate::service::rooms::RoomsResult,
    ids: &[String],
    findings: &mut Vec<Value>,
) -> Result<Option<Vec<RoomRef>>, ServiceError> {
    let mut refs: Vec<RoomRef> = Vec::new();
    for id in ids {
        match qualify_room_in(rooms_read, id) {
            Ok(Some(r)) if !refs.contains(&r) => refs.push(r),
            Ok(Some(_)) => {}
            Ok(None) => findings.push(finding("room_unknown", format!("room {id:?} is not in this project"))),
            Err(ServiceError::Invalid(reason)) => findings.push(finding("room_ambiguous", reason)),
            Err(e) => return Err(e),
        }
    }
    if refs.is_empty() {
        findings.push(finding("no_rooms", "a set needs at least one room".to_string()));
        return Ok(None);
    }
    let mut models: Vec<&str> = refs.iter().map(|r| r.model_id.as_str()).collect();
    models.sort_unstable();
    models.dedup();
    if models.len() > 1 {
        findings.push(finding(
            "several_models",
            format!(
                "the rooms are in {} models ({}); a set is one model's rooms",
                models.len(),
                models.join(", ")
            ),
        ));
    }
    Ok(Some(refs))
}

/// Each room's outline in its model's frame and what the answer says of it (name, number, area, clear height).
pub(super) fn describe(
    state: &AppState,
    project: &str,
    rooms_read: &crate::service::rooms::RoomsResult,
    refs: &[RoomRef],
    findings: &mut Vec<Value>,
) -> Result<(Vec<Vec<Pt>>, Vec<SetRoom>), ServiceError> {
    let found: Vec<_> = refs
        .iter()
        .map(|r| rooms_read.rooms.iter().find(|x| x.model_id == r.model_id && x.room.id == r.room_id))
        .collect();
    let mut rings: Vec<Vec<Pt>> = Vec::new();
    for r in refs {
        match model_room_ring_in(state, project, rooms_read, &SheetRoom::from(r))? {
            Some(ring) => rings.push(ring),
            None => {
                findings.push(finding("room_has_no_outline", format!("room {:?} has no outline", r.room_id)));
                rings.push(Vec::new());
            }
        }
    }
    let heights = clear_heights(state, project, rooms_read, refs)?;
    let set_rooms: Vec<SetRoom> = refs
        .iter()
        .zip(&found)
        .zip(&rings)
        .map(|((r, f), ring)| {
            let (height_mm, height_from) = match heights.get(r) {
                Some(&(h, HeightFrom::Ceiling)) => (h, "ceiling"),
                Some(&(h, HeightFrom::RoomProperty)) => (h, "room_property"),
                None => (DEFAULT_HEIGHT_MM, "default"),
            };
            SetRoom {
                room_id: r.room_id.clone(),
                model_id: r.model_id.clone(),
                name: f.map(|f| f.room.name.clone()).unwrap_or_default(),
                number: f
                    .and_then(|f| f.room.properties.get("Number"))
                    .map(|v| v.value.trim().to_string())
                    .filter(|n| !n.is_empty()),
                area_m2: signed_area(ring).abs() * M2_PER_MM2,
                height_mm,
                height_from,
                base_offset_mm: f.and_then(|f| base_offset_mm(&f.room.properties)),
            }
        })
        .collect();
    let defaulted: Vec<&str> = set_rooms
        .iter()
        .filter(|r| r.height_from == "default")
        .map(|r| r.room_id.as_str())
        .collect();
    if !defaulted.is_empty() {
        findings.push(finding(
            "height_defaulted",
            format!(
                "no ceiling covers and no height is stated for room(s) {}: their elevations are {DEFAULT_HEIGHT_MM} mm tall",
                defaulted.join(", ")
            ),
        ));
    }
    Ok((rings, set_rooms))
}

/// A finding when the rooms are not one group of adjacent rooms by the server's adjacency (`service::adjacency`, the
/// project's default wall tolerance, as the viewer's adjacency band reads it).
pub(super) fn adjacency_finding(
    state: &AppState,
    project: &str,
    rooms_read: &crate::service::rooms::RoomsResult,
    refs: &[RoomRef],
    findings: &mut Vec<Value>,
) {
    let found: Vec<_> = refs
        .iter()
        .filter_map(|r| rooms_read.rooms.iter().find(|x| x.model_id == r.model_id && x.room.id == r.room_id))
        .collect();
    let contract_rooms: Vec<_> = found.iter().map(|f| &f.room).collect();
    if contract_rooms.len() == refs.len() && refs.len() > 1 {
        let policy = state.settings().settings_for(project).map(|b| b.areas.clone()).unwrap_or_default();
        let wall_max = default_wall_max(&policy, rooms_read);
        let edges: Vec<(usize, usize)> = compute_adjacency_indexed(&contract_rooms, wall_max)
            .into_iter()
            .map(|e| (e.ia, e.ib))
            .collect();
        let parts = groups(refs.len(), &edges);
        if parts.len() > 1 {
            let named: Vec<String> = parts
                .iter()
                .map(|g| g.iter().map(|&i| refs[i].room_id.as_str()).collect::<Vec<_>>().join(" + "))
                .collect();
            findings.push(finding(
                "not_adjacent",
                format!(
                    "the rooms are {} groups that share no wall ({}); a set is one group of adjacent rooms",
                    parts.len(),
                    named.join("; ")
                ),
            ));
        }
    }
}

/// The set as one room: the rectangle round all its rooms, their summed area and item count.
pub(super) fn set_signature(
    ctx: &Context,
    refs: &[RoomRef],
    rings: &[Vec<Pt>],
    set_rooms: &[SetRoom],
) -> Option<Signature> {
    set_rectangle(rings).map(|(long, short)| Signature {
        area_m2: set_rooms.iter().map(|r| r.area_m2).sum(),
        proportion: if short > 0.0 { long / short } else { 1.0 },
        items: refs.iter().map(|r| ctx.item_count(r)).sum(),
    })
}

/// The library sheets ranked against the set, best first, and a finding for those that cannot be ranked.
pub(super) fn rank_set(
    ctx: &Context,
    sheets: &[SheetRecord],
    signature: Option<&Signature>,
    findings: &mut Vec<Value>,
) -> Vec<crate::service::sheet_suggest::Suggestion> {
    let (ranked, unresolved, unassigned) = match signature {
        Some(sig) => ctx.rank_sheets(sig, sheets),
        None => (Vec::new(), Vec::new(), 0),
    };
    if unassigned + unresolved.len() > 0 {
        findings.push(finding(
            "sheets_not_ranked",
            format!(
                "{} of {} library sheets cannot be ranked: they carry no room figures and name no room on the server \
                 (push them again from the Sheets button)",
                unassigned + unresolved.len(),
                sheets.len()
            ),
        ));
    }
    ranked
}

/// The views of the set on `sheet`'s scales. `None` (and a finding) when the sheet has no plan viewport to take a
/// scale from.
#[allow(clippy::too_many_arguments)]
pub(super) fn set_views(
    state: &AppState,
    project: &str,
    rooms_read: &crate::service::rooms::RoomsResult,
    sheet: &SheetRecord,
    refs: &[RoomRef],
    rings: &[Vec<Pt>],
    set_rooms: &[SetRoom],
    findings: &mut Vec<Value>,
) -> Result<Option<SetViews>, ServiceError> {
    let body = &sheet.sheet;
    let Some(plan_scale) = ports_of(body, "floor plan").first().and_then(|p| scale_of(p)) else {
        findings.push(finding(
            "sheet_has_no_plan",
            format!("library sheet {} has no plan viewport", sheet.sheet_number),
        ));
        return Ok(None);
    };
    // the sheet's room as every transfer reads it: the outline stored with the sheet first, else the room it links to
    // (a sheet sent by the Sheets button links to none)
    let template = template_ring(state, project, Some(rooms_read), sheet)?.ok();
    let all: Vec<Pt> = rings.iter().flatten().copied().collect();
    let turn = set_turn(template.as_deref().unwrap_or(&[]), rings);
    if let Some(why) = set_turn_doubt(template.as_deref().unwrap_or(&[]), rings) {
        findings.push(finding("plan_turn_uncertain", format!("{why}: check it")));
    }
    let crop = template.as_deref().and_then(|t| plan_crop_turned(body, t, &all, turn)).or_else(|| {
        findings.push(finding(
            "plan_framing_unknown",
            format!(
                "the library sheet's room or plan crop cannot be read: the plan is the set plus {FALLBACK_CROP_MARGIN_MM} mm"
            ),
        ));
        fallback_crop(&all, turn)
    });
    let Some(crop) = crop else {
        return Ok(None);
    };
    let plan = SetPlanView {
        paper_mm: viewport_mm(
            [
                (crop.max[0] - crop.min[0]) / plan_scale,
                (crop.max[1] - crop.min[1]) / plan_scale,
            ],
            [0.0; 4],
        ),
        crop,
        scale: plan_scale,
    };
    let elevation_scale = ports_of(body, "elevation").first().and_then(|p| scale_of(p)).unwrap_or(plan_scale);
    let around = elevation_offsets(state, project);
    let mut elevations: Vec<SetElevation> = refs
        .iter()
        .zip(rings)
        .zip(set_rooms)
        .flat_map(|((r, ring), room)| room_elevations(&r.room_id, ring, room.height_mm, elevation_scale))
        .collect();
    for e in &mut elevations {
        e.paper_mm = viewport_mm(e.paper_mm, around);
    }
    let schedule_paper = ports_of(body, "schedule").first().and_then(|p| paper_of(p));
    let schedules = match schedule_paper {
        Some(paper_mm) => refs
            .iter()
            .map(|r| SetSchedule { room_id: r.room_id.clone(), paper_mm, estimate: true })
            .collect(),
        None => Vec::new(),
    };
    let footprint = [plan.crop.max[0] - plan.crop.min[0], plan.crop.max[1] - plan.crop.min[1]];
    let three_d = ports_of(body, "three d")
        .first()
        .and_then(|p| three_d_paper(p, footprint, plan_scale).or_else(|| paper_of(p)))
        .map(|paper_mm| SetThreeD { paper_mm, estimate: true });
    Ok(Some(SetViews { plan, elevations, schedules, three_d }))
}

/// How wide and high a box of `size` is seen by a view looking along `forward` with `up`.
fn box_extent(forward: [f64; 3], up: [f64; 3], size: [f64; 3]) -> Option<[f64; 2]> {
    let unit = |v: [f64; 3]| {
        let len = v.iter().map(|c| c * c).sum::<f64>().sqrt();
        (len > 1e-9).then(|| v.map(|c| c / len))
    };
    let (f, u) = (unit(forward)?, unit(up)?);
    let right = [
        f[1] * u[2] - f[2] * u[1],
        f[2] * u[0] - f[0] * u[2],
        f[0] * u[1] - f[1] * u[0],
    ];
    let along = |axis: [f64; 3]| axis.iter().zip(size).map(|(a, s)| a.abs() * s).sum::<f64>();
    Some([along(right), along(u)])
}

/// The set's 3D viewport on paper: its section box (the plan crop's `footprint`, the template's height) seen along
/// the template's camera at its scale, plus what the template's viewport had beyond its own crop. A 3D view is
/// exported with no scale, so the plan's stands in. `None` when the template lacks any of that: its own size is used.
/// The same arithmetic as the tasks page's `threeDBox`.
fn three_d_paper(port: &Value, footprint: [f64; 2], plan_scale: f64) -> Option<[f64; 2]> {
    let view = port.get("view")?;
    let num = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64);
    let xyz = |key: &str| {
        let v = view.get(key)?;
        Some([num(v, "x")?, num(v, "y")?, num(v, "z").unwrap_or(0.0)])
    };
    let scale = scale_of(port).filter(|s| *s > 0.0).unwrap_or(plan_scale);
    let (lo, hi) = (xyz("section_box_min")?, xyz("section_box_max")?);
    let seen = box_extent(
        xyz("forward_direction")?,
        xyz("up_direction")?,
        [footprint[0], footprint[1], hi[2] - lo[2]],
    )?;
    let own = paper_of(port)?;
    let crop = view.get("bounding_box")?;
    let margin = [
        own[0] - (num(crop, "max_x")? - num(crop, "min_x")?) / scale,
        own[1] - (num(crop, "max_y")? - num(crop, "min_y")?) / scale,
    ];
    let size = [seen[0] / scale + margin[0], seen[1] / scale + margin[1]];
    (size[0] > 0.0 && size[1] > 0.0).then_some(size)
}

/// Revit draws a viewport's box this far outside the crop at the least: its smallest annotation crop offset.
const VIEWPORT_EDGE_MM: f64 = 3.175;

/// The box a view takes on paper: its crop, `[width, height]`, plus on each side the project's offset or Revit's own
/// edge, whichever is more. `around` is `[left, right, top, bottom]`.
fn viewport_mm(crop: [f64; 2], around: [f64; 4]) -> [f64; 2] {
    let [left, right, top, bottom] = around.map(|v| v.max(VIEWPORT_EDGE_MM));
    [crop[0] + left + right, crop[1] + top + bottom]
}

/// The room the project keeps round an elevation for what is laid over it; zeroes when it sets none.
fn elevation_offsets(state: &AppState, project: &str) -> [f64; 4] {
    state
        .settings()
        .settings_for(project)
        .and_then(|s| s.sheet_layout.elevation)
        .map_or([0.0; 4], |o| o.sides())
}

/// The set's box in the turned frame plus [`FALLBACK_CROP_MARGIN_MM`], when the template's framing is unknown.
pub(super) fn fallback_crop(all: &[Pt], turn: Option<crate::service::rls_turn::ViewTurn>) -> Option<PlanCrop> {
    let deg = turn.map_or(0.0, |t| t.angle_deg);
    let seen: Vec<Pt> = all.iter().map(|&p| rotate(p, -deg)).collect();
    let (x0, x1) = seen.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (y0, y1) = seen.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    let m = FALLBACK_CROP_MARGIN_MM;
    let half = ((x1 - x0) / 2.0 + m, (y1 - y0) / 2.0 + m);
    let centre = rotate(((x0 + x1) / 2.0, (y0 + y1) / 2.0), deg);
    Some(PlanCrop {
        min: [centre.0 - half.0, centre.1 - half.1],
        max: [centre.0 + half.0, centre.1 + half.1],
        offsets_mm: crate::service::rls_plan::CropOffsets { left: m, right: m, bottom: m, top: m },
        turn,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_3d_view_is_its_section_box_seen_along_the_template_s_camera() {
        // looking along +y, level: the box's width across and its height up
        let port = serde_json::json!({
            "bounding_box": {"min_x": 0.0, "min_y": 0.0, "max_x": 106.0, "max_y": 66.0},
            "view": {
                "view_scale": 0,
                "forward_direction": {"x": 0.0, "y": 1.0, "z": 0.0},
                "up_direction": {"x": 0.0, "y": 0.0, "z": 1.0},
                "section_box_min": {"x": 0.0, "y": 0.0, "z": 0.0},
                "section_box_max": {"x": 5000.0, "y": 4000.0, "z": 3000.0},
                "bounding_box": {"min_x": 0.0, "min_y": 0.0, "max_x": 5000.0, "max_y": 3000.0},
            },
        });
        let [w, h] = three_d_paper(&port, [8000.0, 2000.0], 50.0).unwrap();
        assert!((w - 166.0).abs() < 1e-9 && (h - 66.0).abs() < 1e-9, "{w} {h}");
        assert!(three_d_paper(&serde_json::json!({"view": {}}), [1.0, 1.0], 50.0).is_none());
    }

    #[test]
    fn a_viewport_is_its_crop_plus_each_side_s_offset_or_revit_s_edge() {
        let [w, h] = viewport_mm([100.0, 50.0], [0.0; 4]);
        assert!((w - 106.35).abs() < 1e-9 && (h - 56.35).abs() < 1e-9, "{w} {h}");
        // left 12, right 1 (under Revit's edge), top 35, bottom 5
        let [w, h] = viewport_mm([100.0, 50.0], [12.0, 1.0, 35.0, 5.0]);
        assert!((w - 115.175).abs() < 1e-9 && (h - 90.0).abs() < 1e-9, "{w} {h}");
    }
}
