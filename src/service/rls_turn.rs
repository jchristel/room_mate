//! How far a create-RLS task's new plan view is turned, so a room at an angle sits on its sheet the way the
//! template's room sits on the template sheet.
//!
//! **The walls decide, not the room's angle** (2026-11-12). A room at an angle is squared up by any of four
//! turns a quarter apart, and the room's angle (`dominant_angle_deg`) names only the one within 45 degrees, which
//! at 45 is decided by rounding: measured in Revit on a room at 45, the angle rule turned it -45 and a
//! longest-wall rule +45, a quarter turn apart, one putting its long side up the sheet and the other across it.
//! The template sheet already says which: its plan shows its room a certain way round. So each template wall is
//! paired with the target's by the cyclic shift that fits the shapes ([`wall_pairing`], over
//! `blueprint_resolve::shift_costs`, the pairing the elevations and a bound room tag are placed by too, so the plan,
//! the elevations and the tag agree on which wall is which), and the
//! turn is the length-weighted mean of the pairs' differences in direction, over the whole circle. An L built the
//! other way round gets a half turn, so its notch is where the template's is on the sheet.
//!
//! **A tie of shape goes to the smaller turn** ([`wall_pairing`]). A rectangle fits its template two ways a half
//! turn apart (a square four ways), and shape cannot choose: best_shift alone turned a rectangle at 30 degrees by
//! -150, upside down on the sheet. So of the pairings within `SHAPE_TIE` of the best, the one needing the least
//! turn is taken, and the elevations are placed by the SAME pairing (`rls_plan::transfer`), so a view that looked
//! at the template's bottom wall looks at the wall at the bottom of this room's plan.
//!
//! **Rooms with a different number of coarse edges** cannot be paired; they are squared up by the smallest turn,
//! the difference of the two rooms' angles folded into (-45, 45], and say so (`TurnBy::RoomAngle`).
//!
//! **The template's plan view is taken to be unturned** in its own model: duHast exports its crop's Min and Max,
//! not its transform, so a template made from a turned view would be read as if it were not.
//!
//! **How the plug-in turns it** was measured in Revit 2026 (the rotated room probe): a plan ignores a turned
//! `CropBox.Transform`, so the element that draws the crop (the view's id + 2, with no category) is rotated
//! about the crop's centre (duHast `views_crop.rotate_view_crop_without_transaction_wrapper`). A turn about the
//! crop's own centre keeps its size, so the crop can be set first and turned after.

use serde::{Deserialize, Serialize};

use super::blueprint_geometry::{coarse_outline, dominant_angle_deg, dot, edges, Pt};
use super::blueprint_resolve::{shift_costs, SHAPE_TIE};

/// A turn smaller than this is no turn: a square room's float noise, or a room a hair off its template, keeps the
/// plan as it was.
pub const MIN_TURN_DEG: f64 = 0.05;

/// A room whose main direction is within this of the grid is square to it: walls drawn a little off (a real model
/// has over a hundred rooms between 0.05 and 0.5 degrees) are drawing, not the building's shape.
pub const SQUARE_TOLERANCE_DEG: f64 = 1.0;

/// How the turn was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnBy {
    /// Each template wall paired with this room's (the elevations' pairing).
    Walls,
    /// The rooms have a different number of coarse edges: the smallest turn that squares this room up the way
    /// the template's is.
    RoomAngle,
}

/// The new plan view's turn: counter-clockwise, in degrees, of the view's right direction from the model's x axis,
/// about the centre of its crop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewTurn {
    pub angle_deg: f64,
    pub by: TurnBy,
}

/// `deg` brought into (-180, 180].
fn wrap(deg: f64) -> f64 {
    let d = deg.rem_euclid(360.0);
    if d > 180.0 {
        d - 360.0
    } else {
        d
    }
}

/// `deg` brought into (-45, 45].
fn fold_quarter(deg: f64) -> f64 {
    let d = deg.rem_euclid(90.0);
    if d > 45.0 {
        d - 90.0
    } else {
        d
    }
}

/// The turn, in degrees in (-180, 180], that carries `tc`'s edges onto `gc`'s paired by `shift`: the
/// length-weighted mean of each pair's difference in direction. None when the edges have no length.
fn turn_of(tc: &[Pt], gc: &[Pt], shift: usize) -> Option<f64> {
    let (te, ge) = (edges(tc), edges(gc));
    let (mut s, mut c) = (0.0, 0.0);
    for (i, t) in te.iter().enumerate() {
        let g = &ge[(i + shift) % ge.len()];
        let d = g.t.1.atan2(g.t.0) - t.t.1.atan2(t.t.0);
        let w = t.len.min(g.len);
        s += w * d.sin();
        c += w * d.cos();
    }
    (s.hypot(c) >= 1e-9).then(|| wrap(s.atan2(c).to_degrees()))
}

/// Whether a room's walls run along the grid: its main direction is within [`SQUARE_TOLERANCE_DEG`] of a multiple of
/// a quarter turn, in its model's frame. Such a room's plan is never turned.
pub fn is_square(fine: &[Pt]) -> bool {
    on_grid(&main_directions(&[fine]))
}

fn on_grid(directions: &[WallDirection]) -> bool {
    directions.first().is_some_and(|d| d.deg.abs() <= SQUARE_TOLERANCE_DEG)
}

/// How far the paired walls face the same way, from 1 (every pair does) to -1: the length-weighted mean of the cosine
/// of each pair's difference in direction. Not the mean TURN of [`turn_of`], where walls a quarter turn left and a
/// quarter turn right cancel to none.
fn alignment(tc: &[Pt], gc: &[Pt], shift: usize) -> f64 {
    let (te, ge) = (edges(tc), edges(gc));
    let (mut sum, mut weight) = (0.0, 0.0);
    for (i, t) in te.iter().enumerate() {
        let g = &ge[(i + shift) % ge.len()];
        let w = t.len.min(g.len);
        sum += w * dot(t.t, g.t);
        weight += w;
    }
    if weight > 0.0 {
        sum / weight
    } else {
        0.0
    }
}

/// Which of `gc`'s edges each of `tc`'s is (the cyclic shift) and the turn between them, for two COARSE outlines
/// with the same number of edges: of the shifts within `SHAPE_TIE` of the best fit, the one needing the least turn.
/// None when the counts differ or the outlines have no length.
///
/// **A target square to the grid ([`is_square`]) is paired by the way its walls face, not by shape**: its plan is not
/// turned, so a template wall is the wall of this room facing the same way, or the plan and the elevations beside it
/// would disagree on which wall is which.
pub fn wall_pairing(tc: &[Pt], gc: &[Pt], target_square: bool) -> Option<(usize, f64)> {
    if tc.len() != gc.len() || tc.len() < 3 {
        return None;
    }
    let costs = shift_costs(tc, gc);
    if target_square {
        // the walls facing most alike; of equals, the better fit in shape
        let (shift, _) = costs
            .into_iter()
            .max_by(|a, b| alignment(tc, gc, a.0).total_cmp(&alignment(tc, gc, b.0)).then(b.1.total_cmp(&a.1)))?;
        return Some((shift, turn_of(tc, gc, shift)?));
    }
    let best = costs.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
    costs
        .into_iter()
        .filter(|c| c.1 <= best + SHAPE_TIE)
        .filter_map(|(shift, _)| Some((shift, turn_of(tc, gc, shift)?)))
        .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
}

/// Wall segments this close in direction, modulo a quarter turn, are one direction's.
const SAME_DIRECTION_DEG: f64 = 0.5;

/// A direction speaks for a room only when its walls are this share of the boundary: a curve has none that does.
const MIN_MAIN_SHARE: f64 = 0.25;

/// A second direction this close in length to the first makes "the main one" a matter of chance.
const COMPETING_SHARE: f64 = 0.8;

/// How far the turn worked out from the main wall directions may be from the one the paired coarse edges give.
pub const AGREE_DEG: f64 = 10.0;

/// A direction walls run in, modulo a quarter turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallDirection {
    /// Degrees in (-45, 45].
    pub deg: f64,
    /// The share of the boundary running this way or at right angles to it.
    pub share: f64,
}

/// The directions that speak for `rings` (fine outlines, taken together), the longest first: every wall segment,
/// grouped with those parallel or at right angles to it, a group counting from [`MIN_MAIN_SHARE`].
///
/// **Measured on the walls, never on an average of them or on a simplified outline.** An average of two directions
/// lands between them, on no wall; a simplified outline can carry an edge no wall has.
pub fn main_directions(rings: &[&[Pt]]) -> Vec<WallDirection> {
    let mut walls: Vec<(f64, f64)> = rings
        .iter()
        .flat_map(|r| edges(r))
        .map(|e| (e.t.1.atan2(e.t.0).to_degrees(), e.len))
        .collect();
    walls.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = walls.iter().map(|w| w.1).sum();
    // (the longest wall's direction, sum of length, and of 4 * angle as a vector)
    let mut groups: Vec<(f64, f64, f64, f64)> = Vec::new();
    for (deg, len) in walls {
        let (sin, cos) = (4.0 * deg).to_radians().sin_cos();
        match groups.iter_mut().find(|g| fold_quarter(deg - g.0).abs() < SAME_DIRECTION_DEG) {
            Some(g) => {
                g.1 += len;
                g.2 += len * sin;
                g.3 += len * cos;
            }
            None => groups.push((deg, len, len * sin, len * cos)),
        }
    }
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    groups
        .into_iter()
        .filter(|g| total > 0.0 && g.1 >= MIN_MAIN_SHARE * total)
        .map(|g| {
            let deg = g.2.atan2(g.3).to_degrees() / 4.0;
            // float noise on an already square wall is not a turn
            WallDirection { deg: if deg.abs() < 0.001 { 0.0 } else { deg }, share: g.1 / total }
        })
        .collect()
}

/// The angle a room is squared to: its main wall direction, else the average of its coarse walls.
pub fn room_angle(fine: &[Pt]) -> f64 {
    main_directions(&[fine])
        .first()
        .map_or_else(|| dominant_angle_deg(&coarse_outline(fine)), |d| d.deg)
}

fn competing(directions: &[WallDirection]) -> bool {
    matches!(directions, [first, second, ..] if second.share >= COMPETING_SHARE * first.share)
}

const NO_AGREEMENT: &str = "the plan's turn was taken from the simplified outlines, because no main wall direction of the two rooms agrees with it";
const NO_MAIN: &str =
    "the plan's turn is an average, because a room has no main wall direction (a curved or very irregular outline)";
const TWO_MAINS: &str = "the plan's turn follows one of two wall directions that are about as long as each other";

/// A turn worked out, and why a person should look at it, when they should.
struct Judged {
    angle_deg: f64,
    by: TurnBy,
    doubt: Option<&'static str>,
}

/// No turn: the walls already run along the grid, whatever the template's do.
fn square_to_grid(two_mains: bool) -> Judged {
    Judged { angle_deg: 0.0, by: TurnBy::RoomAngle, doubt: two_mains.then_some(TWO_MAINS) }
}

/// A room square to the grid is not turned. Otherwise, with the same number of coarse edges the paired walls say roughly how far, and which quarter; the exact angle is
/// the difference between the two rooms' main wall directions, taken in the quarter nearest that. The target's
/// directions are tried longest first, so a room with two of them does not answer from the family the template did
/// not use. With different counts there is nothing to pair: the smallest turn between the main directions.
fn judge(template: &[Pt], target: &[Pt]) -> Option<Judged> {
    let (tc, gc) = (coarse_outline(template), coarse_outline(target));
    let (tm, gm) = (main_directions(&[template]), main_directions(&[target]));
    if is_square(target) {
        return Some(square_to_grid(competing(&gm)));
    }
    if tc.len() == gc.len() && tc.len() >= 3 {
        let rough = wall_pairing(&tc, &gc, false)?.1;
        let exact = tm.first().and_then(|t| {
            gm.iter()
                .map(|g| {
                    let between = g.deg - t.deg;
                    wrap(between + 90.0 * ((rough - between) / 90.0).round())
                })
                .find(|a| wrap(a - rough).abs() <= AGREE_DEG)
        });
        let doubt = exact.is_none().then_some(NO_AGREEMENT);
        return Some(Judged { angle_deg: exact.unwrap_or(rough), by: TurnBy::Walls, doubt });
    }
    let (angle_deg, doubt) = match (tm.first(), gm.first()) {
        (Some(t), Some(g)) => (fold_quarter(g.deg - t.deg), (competing(&tm) || competing(&gm)).then_some(TWO_MAINS)),
        _ => (fold_quarter(dominant_angle_deg(target) - dominant_angle_deg(template)), Some(NO_MAIN)),
    };
    Some(Judged { angle_deg, by: TurnBy::RoomAngle, doubt })
}

/// The ONE plan of a set, not turned when the rooms' walls together run along the grid: no single room to pair walls with, so the smallest turn between the main direction of all
/// the rooms' walls together and the template's.
fn judge_set(template: &[Pt], rooms: &[Vec<Pt>]) -> Option<Judged> {
    let rings: Vec<&[Pt]> = rooms.iter().map(Vec::as_slice).collect();
    let (tm, sm) = (main_directions(&[template]), main_directions(&rings));
    if on_grid(&sm) {
        return Some(square_to_grid(competing(&sm)));
    }
    // a sheet whose room cannot be read is taken as square to the axes, as an empty outline always was
    let template_deg = if template.len() < 3 { Some(0.0) } else { tm.first().map(|t| t.deg) };
    let (angle_deg, doubt) = match (template_deg, sm.first()) {
        (Some(t), Some(s)) => (fold_quarter(s.deg - t), (competing(&tm) || competing(&sm)).then_some(TWO_MAINS)),
        _ => {
            let all: Vec<_> = rooms.iter().flat_map(|r| edges(&coarse_outline(r))).collect();
            let (s, c) = all.iter().fold((0.0, 0.0), |(s, c), e| {
                let a = 4.0 * e.t.1.atan2(e.t.0);
                (s + e.len * a.sin(), c + e.len * a.cos())
            });
            if f64::hypot(s, c) < 1e-9 {
                return None;
            }
            (
                fold_quarter(f64::atan2(s, c).to_degrees() / 4.0 - dominant_angle_deg(template)),
                Some(NO_MAIN),
            )
        }
    };
    Some(Judged { angle_deg, by: TurnBy::RoomAngle, doubt })
}

fn as_turn(judged: Option<Judged>) -> Option<ViewTurn> {
    judged
        .filter(|j| j.angle_deg.abs() >= MIN_TURN_DEG)
        .map(|j| ViewTurn { angle_deg: j.angle_deg, by: j.by })
}

/// How far to turn the plan view of `target` so it shows the room as the template's plan shows `template` ([`judge`]).
/// Both are the FINE outline, counter-clockwise, each in its own model's frame. None when no turn is needed
/// ([`MIN_TURN_DEG`]) or the outlines have no length.
pub fn view_turn(template: &[Pt], target: &[Pt]) -> Option<ViewTurn> {
    as_turn(judge(template, target))
}

/// Why the turn of [`view_turn`] is worth a person's look, when it is. Asked whether or not there is a turn.
pub fn view_turn_doubt(template: &[Pt], target: &[Pt]) -> Option<&'static str> {
    judge(template, target)?.doubt
}

/// How far to turn the ONE plan of a set of adjacent rooms (`rls_set`, [`judge_set`]). A room of the set at another
/// angle than the rest sits skewed on the plan: the elevations, which belong to each room, are still square to it.
pub fn set_turn(template: &[Pt], rooms: &[Vec<Pt>]) -> Option<ViewTurn> {
    as_turn(judge_set(template, rooms))
}

/// Why the turn of [`set_turn`] is worth a person's look, when it is.
pub fn set_turn_doubt(template: &[Pt], rooms: &[Vec<Pt>]) -> Option<&'static str> {
    judge_set(template, rooms)?.doubt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::blueprint_geometry::rotate;

    #[test]
    fn a_set_turns_by_its_walls_together_and_the_longer_walls_win() {
        let corridor = turned(&rect(12_000.0, 1_800.0), 30.0, (0.0, 0.0));
        let cupboard = turned(&rect(900.0, 600.0), 10.0, (0.0, 5_000.0));
        let t = set_turn(&rect(4000.0, 3000.0), &[corridor.clone(), cupboard]).unwrap();
        assert!((t.angle_deg - 30.0).abs() < 1e-9, "the walls' own direction, no average: {t:?}");
        assert_eq!(TurnBy::RoomAngle, t.by);
        assert_eq!(None, set_turn(&rect(4000.0, 3000.0), &[rect(5000.0, 2000.0), rect(1000.0, 1000.0)]));
    }

    fn rect(w: f64, h: f64) -> Vec<Pt> {
        vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
    }

    fn turned(ring: &[Pt], deg: f64, by: Pt) -> Vec<Pt> {
        ring.iter().map(|&p| rotate(p, deg)).map(|(x, y)| (x + by.0, y + by.1)).collect()
    }

    fn angle(template: &[Pt], target: &[Pt]) -> f64 {
        view_turn(template, target).map_or(0.0, |t| t.angle_deg)
    }

    #[test]
    fn a_room_at_30_degrees_turns_its_plan_30_degrees() {
        let t = view_turn(&rect(4000.0, 3000.0), &turned(&rect(5000.0, 3500.0), 30.0, (20_000.0, -8_000.0))).unwrap();
        assert!((t.angle_deg - 30.0).abs() < 1e-9, "{t:?}");
        assert_eq!(TurnBy::Walls, t.by);
    }

    /// The measured case: at 45 degrees the room's angle could go either way; the template's long side across the
    /// sheet decides, so the long side stays across it whichever way the room is drawn.
    #[test]
    fn at_45_degrees_the_template_s_walls_choose_the_quarter_turn() {
        let template = rect(4000.0, 3000.0); // long side along x
        let long_up_left = turned(&rect(4000.0, 3000.0), 45.0, (0.0, 0.0));
        let long_up_right = turned(&rect(4000.0, 3000.0), -45.0, (0.0, 0.0));
        assert!((angle(&template, &long_up_left) - 45.0).abs() < 1e-9);
        assert!((angle(&template, &long_up_right) + 45.0).abs() < 1e-9);
        // a portrait template turns the same landscape room the other quarter
        let portrait = rect(3000.0, 4000.0);
        let a = angle(&portrait, &long_up_left);
        assert!((a + 45.0).abs() < 1e-9 || (a - 135.0).abs() < 1e-9, "{a}");
    }

    /// An L whose arms are mirrored in no way: off the grid and past a half turn, it is turned all the way back, not by
    /// the smallest turn that would square it with its notch in the wrong corner.
    #[test]
    fn an_l_off_the_grid_is_turned_back_all_the_way() {
        let l = vec![
            (0.0, 0.0),
            (6000.0, 0.0),
            (6000.0, 2000.0),
            (2500.0, 2000.0),
            (2500.0, 4000.0),
            (0.0, 4000.0),
        ];
        let t = view_turn(&l, &turned(&l, 240.0, (1_000.0, 1_000.0))).unwrap();
        assert!((t.angle_deg + 120.0).abs() < 1e-6, "{t:?}");
        // and on the grid, whichever quarter it is drawn in, it is left as it is
        for quarter in [90.0, 180.0, 270.0] {
            assert_eq!(None, view_turn(&l, &turned(&l, quarter, (1_000.0, 1_000.0))), "{quarter}");
        }
    }

    #[test]
    fn a_room_within_a_degree_of_the_grid_is_on_it() {
        let template = rect(4000.0, 3000.0);
        assert!(is_square(&turned(&template, 0.9, (0.0, 0.0))));
        assert_eq!(None, view_turn(&template, &turned(&template, -0.9, (0.0, 0.0))));
        assert_eq!(None, set_turn(&template, &[turned(&template, 90.6, (0.0, 0.0))]));
        assert!((angle(&template, &turned(&template, 1.5, (0.0, 0.0))) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn a_room_on_the_grid_is_not_turned_whatever_its_template() {
        let portrait = rect(3000.0, 4000.0);
        assert_eq!(None, view_turn(&portrait, &rect(4000.0, 3000.0)));
        assert_eq!(None, view_turn(&turned(&portrait, 30.0, (0.0, 0.0)), &rect(4000.0, 3000.0)));
        assert_eq!(None, set_turn(&turned(&portrait, 30.0, (0.0, 0.0)), &[rect(4000.0, 3000.0)]));
    }

    /// Its walls are then paired by the way they face, so the elevations agree with the unturned plan.
    #[test]
    fn a_room_on_the_grid_pairs_walls_that_face_the_same_way() {
        // a portrait template, a landscape room: by shape the long walls would pair, a quarter turn apart
        let (template, target) = (rect(3000.0, 4000.0), rect(4000.0, 3000.0));
        assert!(is_square(&target));
        assert_eq!(Some((0, 0.0)), wall_pairing(&template, &target, true));
        assert!(wall_pairing(&template, &target, false).unwrap().1.abs() > 80.0);
        // a template off the grid pairs by the smallest rotation
        let (shift, turn) = wall_pairing(&turned(&template, 30.0, (0.0, 0.0)), &target, true).unwrap();
        assert!(shift == 0 && (turn + 30.0).abs() < 1e-9, "{shift} {turn}");
    }

    #[test]
    fn a_square_room_or_one_a_hair_off_is_not_turned() {
        assert_eq!(None, view_turn(&rect(4000.0, 3000.0), &rect(4100.0, 2900.0)));
        assert_eq!(None, view_turn(&rect(4000.0, 3000.0), &turned(&rect(4000.0, 3000.0), 0.01, (0.0, 0.0))));
    }

    #[test]
    fn rooms_with_different_edge_counts_are_squared_up_by_the_smallest_turn() {
        let l = vec![
            (0.0, 0.0),
            (6000.0, 0.0),
            (6000.0, 2000.0),
            (2500.0, 2000.0),
            (2500.0, 4000.0),
            (0.0, 4000.0),
        ];
        let t = view_turn(&rect(4000.0, 3000.0), &turned(&l, 120.0, (0.0, 0.0))).unwrap();
        assert!((t.angle_deg - 30.0).abs() < 1e-6, "{t:?}");
        assert_eq!(TurnBy::RoomAngle, t.by);
    }

    /// A chamfered corner pulls an average off the walls; the main direction is the walls'.
    #[test]
    fn a_chamfer_does_not_move_the_turn_off_the_walls() {
        let chamfered = [
            (0.0, 0.0),
            (4000.0, 0.0),
            (4000.0, 2300.0),
            (3300.0, 3000.0),
            (0.0, 3000.0),
        ];
        let t = view_turn(&rect(4000.0, 3000.0), &turned_by(&chamfered, 20.0)).unwrap();
        assert!((t.angle_deg - 20.0).abs() < 1e-9, "{t:?}");
        assert_eq!(None, view_turn_doubt(&rect(4000.0, 3000.0), &turned_by(&chamfered, 20.0)));
    }

    /// A round room has no wall that speaks for it: the old answer, and said.
    #[test]
    fn a_curved_room_keeps_the_coarse_turn_and_says_so() {
        let round: Vec<Pt> = (0..24).map(|k| rotate((3000.0, 0.0), 15.0 * f64::from(k))).collect();
        assert!(main_directions(&[round.as_slice()]).is_empty());
        assert!(view_turn_doubt(&rect(4000.0, 3000.0), &round).is_some());
    }

    /// Two directions of nearly equal length: the one that agrees with the paired walls is taken.
    #[test]
    fn the_direction_the_paired_walls_agree_with_is_taken() {
        let square = rect(4000.0, 4000.0);
        // a parallelogram whose slanted sides are a little longer than its level ones
        let slanted = [(0.0, 0.0), (4000.0, 0.0), (6052.0, 3600.0), (2052.0, 3600.0)];
        let main = main_directions(&[slanted.as_slice()]);
        assert!(main.len() == 2 && main[0].deg.abs() > 20.0, "{main:?}");
        let angle = view_turn(&square, &slanted).map_or(0.0, |t| t.angle_deg);
        let rough = wall_pairing(&square, &slanted, false).unwrap().1;
        assert!((angle - rough).abs() <= AGREE_DEG, "{angle} against {rough}");
    }

    fn turned_by(ring: &[Pt], deg: f64) -> Vec<Pt> {
        turned(ring, deg, (0.0, 0.0))
    }
}
