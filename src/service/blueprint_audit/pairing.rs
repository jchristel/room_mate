//! How items and elements are paired: the assignment of the items of one code to the elements of that code by cost, and
//! the place, code and substitution passes that turn pairs into verdicts.

use std::collections::BTreeSet;

use roommate_shared::settings::BlueprintAuditPolicy;

use super::kit::compare_kit;
use super::model::*;
use super::verdicts::{origin_of, unmatched_item, verdict_for_element};
use crate::service::blueprint_geometry::Pt;

pub(super) fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The signed difference of two unit vectors' headings, absolute, degrees in `0..=180`.
pub(super) fn turn_between(a: Pt, b: Pt) -> f64 {
    (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1).to_degrees().abs()
}

/// Minimum-total-cost assignment of `rows` to `cols` (Hungarian, potentials form), for a cost matrix that is
/// not necessarily square. Returns, per row, the column it is paired with. Groups are the items of ONE code in
/// ONE room, so the cubic cost is a few elements.
pub(super) fn assign(cost: &[Vec<f64>], rows: usize, cols: usize) -> Vec<Option<usize>> {
    if rows == 0 || cols == 0 {
        return vec![None; rows];
    }
    if rows > cols {
        // Solve the transpose and read the answer back.
        let t: Vec<Vec<f64>> = (0..cols).map(|c| (0..rows).map(|r| cost[r][c]).collect()).collect();
        let by_col = assign(&t, cols, rows);
        let mut out = vec![None; rows];
        for (c, r) in by_col.iter().enumerate() {
            if let Some(r) = r {
                out[*r] = Some(c);
            }
        }
        return out;
    }
    // rows <= cols: e-maxx's potentials form, 1-based.
    let (n, m) = (rows, cols);
    let mut u = vec![0.0_f64; n + 1];
    let mut v = vec![0.0_f64; m + 1];
    let mut p = vec![0_usize; m + 1];
    let mut way = vec![0_usize; m + 1];
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0_usize;
        let mut minv = vec![f64::INFINITY; m + 1];
        let mut used = vec![false; m + 1];
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (p[j0], f64::INFINITY, 0_usize);
            for j in 1..=m {
                if !used[j] {
                    let cur = cost[i0 - 1][j - 1] - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=m {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut out = vec![None; n];
    for j in 1..=m {
        if p[j] != 0 {
            out[p[j] - 1] = Some(j - 1);
        }
    }
    out
}

/// Middle to middle; infinite for an element the model gave no position, so it is never near anything.
pub(super) fn centre_distance(l: &Layout, e: &Element) -> f64 {
    e.centre.map_or(f64::INFINITY, |c| dist(l.centre, c))
}

/// Which element each item of one code takes, and which of those pairs the ledger recorded rather than the match
/// worked out. Past `cap` every distance costs the same, so one far pair does not drag the others.
pub(super) fn pair_one_code(
    items: &[&Layout],
    found: &[&Element],
    cap: f64,
) -> (Vec<Option<usize>>, Vec<Option<PairedBy>>) {
    let mut pairing: Vec<Option<usize>> = vec![None; items.len()];
    let mut recorded: Vec<Option<PairedBy>> = vec![None; items.len()];
    let mut claimed = vec![false; found.len()];
    // The ledger first, then the source room's own ids: a record outranks an id that may have been reused.
    for by in [PairedBy::Ledger, PairedBy::SourceId] {
        for (i, l) in items.iter().enumerate() {
            if recorded[i].is_some() {
                continue;
            }
            let named = |e: &Element| match by {
                PairedBy::Ledger => e.placed_item.as_deref() == Some(&l.id),
                _ => e.source_item.as_deref() == Some(&l.id),
            };
            let nearest = (0..found.len())
                .filter(|&j| !claimed[j] && found[j].centre.is_some() && named(found[j]))
                .min_by(|&a, &b| centre_distance(l, found[a]).total_cmp(&centre_distance(l, found[b])));
            if let Some(j) = nearest {
                pairing[i] = Some(j);
                recorded[i] = Some(by);
                claimed[j] = true;
            }
        }
    }
    let rest_items: Vec<usize> = (0..items.len()).filter(|&i| recorded[i].is_none()).collect();
    let rest_elements: Vec<usize> = (0..found.len()).filter(|&j| !claimed[j]).collect();
    let cost: Vec<Vec<f64>> = rest_items
        .iter()
        .map(|&i| rest_elements.iter().map(|&j| centre_distance(items[i], found[j]).min(cap)).collect())
        .collect();
    for (row, column) in assign(&cost, rest_items.len(), rest_elements.len()).into_iter().enumerate() {
        pairing[rest_items[row]] = column.map(|c| rest_elements[c]);
    }
    (pairing, recorded)
}

/// The by-place match. **What a task placed is paired first**, to the item it was placed for, at any distance: the
/// record says which is which, so two of a code that swapped places read as two moved. An element whose code is no
/// longer its item's is not paired that way. The rest: within one code, pair items and elements by smallest total distance (not greedy nearest,
/// so two same-code items swap correctly); a pair beyond the near tolerance is not a pair, **unless it is the only
/// item and the only element of its code** (`PairedBy::Count`).
pub(super) fn match_by_place(
    items: &[&Layout],
    found: &[&Element],
    policy: &BlueprintAuditPolicy,
    out: &mut Vec<Verdict>,
) {
    let codes_in_layout: BTreeSet<&str> = items.iter().filter_map(|l| l.code.as_deref()).collect();
    let codes: BTreeSet<&str> = codes_in_layout
        .iter()
        .copied()
        .chain(found.iter().filter_map(|e| e.code.as_deref()))
        .collect();
    // What no pairing took, kept for the substitution pass.
    let mut loose_items: Vec<&Layout> = Vec::new();
    let mut loose_elements: Vec<&Element> = Vec::new();
    // The cap that keeps one far pair from dragging the others: past it every pair costs the same, so the
    // optimum is chosen among the pairs that are in reach.
    let cap = 2.0 * policy.near_tolerance_mm.max(1.0);

    for code in &codes {
        let ls: Vec<&Layout> = items.iter().copied().filter(|l| l.code.as_deref() == Some(code)).collect();
        let es: Vec<&Element> = found.iter().copied().filter(|e| e.code.as_deref() == Some(code)).collect();
        let (pairing, recorded) = pair_one_code(&ls, &es, cap);
        // One of the code on each side: no other pairing exists, so the element is the item however far it has
        // gone (it is in the room, and so is the item). With several of a code the near tolerance stays, because
        // there a far element may be a different one placed on purpose, and pairing it would move it.
        let by_count = ls.len() == 1 && es.len() == 1 && es[0].centre.is_some();
        let mut taken = vec![false; es.len()];
        for (i, l) in ls.iter().enumerate() {
            let Some(j) = pairing[i] else {
                loose_items.push(l);
                continue;
            };
            let d = centre_distance(l, es[j]);
            if d > policy.near_tolerance_mm && !by_count && recorded[i].is_none() {
                loose_items.push(l);
                continue;
            }
            taken[j] = true;
            let turn = es[j].facing.map(|f| turn_between(l.facing, f));
            let facing_agrees = turn.is_none_or(|t| t <= policy.turn_tolerance_deg);
            // Two lines are compared end by end, so one with the right middle and the wrong length or direction is not in
            // place; the worse end is the distance said.
            let d = match (l.ends, es[j].ends) {
                (Some([a, b]), Some([x, y])) => dist(a, x).max(dist(b, y)),
                _ => d,
            };
            let kind = if d <= policy.place_tolerance_mm && facing_agrees {
                VerdictKind::InPlace
            } else {
                VerdictKind::Moved
            };
            let (kit, kit_diff) = compare_kit(l.kit.as_deref(), es[j].kit.as_deref());
            let parameters_differ =
                crate::service::blueprint_parameters::differing(&l.parameters, es[j].properties.as_deref());
            let mirror_differs = matches!((l.mirrored, es[j].mirrored), (Some(a), Some(b)) if a != b);
            // In place and in the right place, but not the same thing inside, or the other hand of it: never `in_place`.
            let kind = match kind {
                VerdictKind::InPlace if kit == KitState::Differs => VerdictKind::KitDiffers,
                VerdictKind::InPlace if mirror_differs => VerdictKind::MirrorDiffers,
                VerdictKind::InPlace if !parameters_differ.is_empty() => VerdictKind::ParametersDiffer,
                other => other,
            };
            let mut v = verdict_for_element(kind, es[j]);
            v.item_id = Some(l.id.clone());
            v.distance_mm = Some(d);
            v.turn_deg = turn;
            v.kit = Some(kit);
            v.mirror_differs = mirror_differs;
            v.parameters_differ = parameters_differ;
            v.kit_diff = kit_diff;
            v.paired_by = recorded[i].or_else(|| {
                (by_count && centre_distance(l, es[j]) > policy.near_tolerance_mm).then_some(PairedBy::Count)
            });
            v.seen_mm = es[j].insertion;
            v.origin_mm = origin_of(es[j]);
            out.push(v);
        }
        for (j, e) in es.iter().enumerate() {
            if !taken[j] {
                loose_elements.push(e);
            }
        }
    }

    let (item_done, element_done) = substitutions(&loose_items, &loose_elements, policy, out);

    // What is left, by code. Both sides left over: the same kind of thing is in the room but not where any item
    // is (extra) and the item is missing. Only elements left over: more than the layout wants (surplus), or a
    // code the layout never had (foreign). Only items left over: missing.
    for code in &codes {
        let ul: Vec<&Layout> = loose_items
            .iter()
            .enumerate()
            .filter(|(i, l)| !item_done[*i] && l.code.as_deref() == Some(code))
            .map(|(_, l)| *l)
            .collect();
        let ue: Vec<&Element> = loose_elements
            .iter()
            .enumerate()
            .filter(|(j, e)| !element_done[*j] && e.code.as_deref() == Some(code))
            .map(|(_, e)| *e)
            .collect();
        let extra_kind = if !ul.is_empty() {
            VerdictKind::Extra
        } else if codes_in_layout.contains(code) {
            VerdictKind::Surplus
        } else {
            VerdictKind::Foreign
        };
        out.extend(ul.iter().map(|l| unmatched_item(l)));
        out.extend(ue.iter().map(|e| verdict_for_element(extra_kind, e)));
    }
}

/// Substitution: something of ANOTHER code stands where an item should (within the place tolerance). It is one
/// finding, not a `foreign` plus a `missing`. Returns which loose items and elements it used.
pub(super) fn substitutions(
    loose_items: &[&Layout],
    loose_elements: &[&Element],
    policy: &BlueprintAuditPolicy,
    out: &mut Vec<Verdict>,
) -> (Vec<bool>, Vec<bool>) {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, l) in loose_items.iter().enumerate() {
        for (j, e) in loose_elements.iter().enumerate() {
            if e.code != l.code
                && let Some(c) = e.centre
            {
                let d = dist(l.centre, c);
                if d <= policy.place_tolerance_mm {
                    pairs.push((d, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut item_done, mut element_done) = (vec![false; loose_items.len()], vec![false; loose_elements.len()]);
    for (d, i, j) in pairs {
        if item_done[i] || element_done[j] {
            continue;
        }
        item_done[i] = true;
        element_done[j] = true;
        let mut v = verdict_for_element(VerdictKind::Substituted, loose_elements[j]);
        v.item_id = Some(loose_items[i].id.clone());
        v.distance_mm = Some(d);
        out.push(v);
    }
    (item_done, element_done)
}

/// Presence by code, for a room the blueprint does not fit: no expected positions, so no pairing by place and
/// no distance. Counts only, per code.
pub(super) fn match_by_code(items: &[&Layout], found: &[&Element], out: &mut Vec<Verdict>) {
    let codes_in_layout: BTreeSet<&str> = items.iter().filter_map(|l| l.code.as_deref()).collect();
    let codes: BTreeSet<&str> = codes_in_layout
        .iter()
        .copied()
        .chain(found.iter().filter_map(|e| e.code.as_deref()))
        .collect();
    for code in &codes {
        let ls: Vec<&&Layout> = items.iter().filter(|l| l.code.as_deref() == Some(code)).collect();
        let es: Vec<&&Element> = found.iter().filter(|e| e.code.as_deref() == Some(code)).collect();
        let both = ls.len().min(es.len());
        for (l, e) in ls.iter().zip(es.iter()).take(both) {
            let mut v = verdict_for_element(VerdictKind::PresentByCode, e);
            v.item_id = Some(l.id.clone());
            out.push(v);
        }
        out.extend(ls.iter().skip(both).map(|l| unmatched_item(l)));
        let more = if codes_in_layout.contains(code) {
            VerdictKind::Surplus
        } else {
            VerdictKind::Foreign
        };
        out.extend(es.iter().skip(both).map(|e| verdict_for_element(more, e)));
    }
}

#[cfg(test)]
mod tests {
    use roommate_shared::settings::BlueprintAuditPolicy;

    use crate::service::blueprint_audit::*;
    use crate::service::blueprint_geometry::Pt;
    use crate::service::blueprint_model::{Hosting, ItemClass};

    fn policy() -> BlueprintAuditPolicy {
        BlueprintAuditPolicy::default()
    }

    fn level_hosting() -> Hosting {
        Hosting {
            placement_type: Some("OneLevelBased".into()),
            host_kind: None,
            face_hosted: false,
        }
    }

    fn item(id: &str, code: Option<&str>, at: Pt) -> Layout {
        Layout {
            gone: None,
            id: id.to_string(),
            code: code.map(str::to_string),
            type_name: format!("type-{id}"),
            family_name: None,
            centre: at,
            facing: (1.0, 0.0),
            ends: None,
            hosting: Some(level_hosting()),
            class: ItemClass::Free,
            kit: None,
            mirrored: None,
            parameters: Vec::new(),
        }
    }

    fn element(id: &str, code: Option<&str>, at: Pt) -> Element {
        Element {
            id: id.to_string(),
            unique_id: Some(format!("u-{id}")),
            code: code.map(str::to_string),
            type_name: format!("type-{id}"),
            family_name: None,
            centre: Some(at),
            insertion: None,
            facing: Some((1.0, 0.0)),
            ends: None,
            hosting: level_hosting(),
            kit: None,
            mirrored: None,
            properties: None,
            placed_item: None,
            placed_code: None,
            source_item: None,
            ring: None,
            type_properties: None,
        }
    }

    fn placed_for(mut e: Element, item: &str) -> Element {
        e.placed_item = Some(item.to_string());
        e
    }

    fn kinds(a: &Audit) -> Vec<(VerdictKind, Option<&str>, Option<&str>)> {
        a.verdicts
            .iter()
            .map(|v| (v.kind, v.item_id.as_deref(), v.element_id.as_deref()))
            .collect()
    }

    fn count(a: &Audit, kind: VerdictKind) -> usize {
        a.counts.get(&kind).copied().unwrap_or(0)
    }

    #[test]
    fn what_a_task_placed_is_paired_to_its_item_at_any_distance_and_two_swapped_read_as_moved() {
        let layout = [
            item("a", Some("GUARD"), (0.0, 0.0)),
            item("b", Some("GUARD"), (3000.0, 0.0)),
        ];
        let swapped = [
            placed_for(element("1", Some("GUARD"), (3000.0, 0.0)), "a"),
            placed_for(element("2", Some("GUARD"), (0.0, 0.0)), "b"),
        ];
        let a = audit(&layout, &swapped, true, &policy());
        assert_eq!(RoomState::Tracked, a.state);
        assert_eq!(
            vec![
                (VerdictKind::Moved, Some("a"), Some("1")),
                (VerdictKind::Moved, Some("b"), Some("2"))
            ],
            kinds(&a)
        );
        assert!(a.verdicts.iter().all(|v| v.paired_by == Some(PairedBy::Ledger)));
    }

    #[test]
    fn a_record_is_taken_before_a_nearer_unrecorded_element_and_the_rest_match_by_place() {
        let layout = [
            item("a", Some("GUARD"), (0.0, 0.0)),
            item("b", Some("GUARD"), (3000.0, 0.0)),
        ];
        let found = [
            element("hand", Some("GUARD"), (0.0, 0.0)),
            placed_for(element("ours", Some("GUARD"), (200.0, 0.0)), "a"),
        ];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(RoomState::Mixed, a.state);
        assert_eq!(3, a.verdicts.len());
        assert_eq!(1, count(&a, VerdictKind::Missing));
        assert_eq!(1, count(&a, VerdictKind::Extra));
        assert!(kinds(&a).contains(&(VerdictKind::Moved, Some("a"), Some("ours"))));
    }

    #[test]
    fn a_recorded_element_whose_code_changed_is_not_paired_by_the_record() {
        let layout = [item("a", Some("GUARD"), (0.0, 0.0))];
        let found = [placed_for(element("1", Some("RAIL"), (2000.0, 0.0)), "a")];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(1, count(&a, VerdictKind::Missing));
        assert_eq!(1, count(&a, VerdictKind::Foreign));
    }

    #[test]
    fn in_the_source_room_an_element_with_the_items_own_id_is_that_item_at_any_distance_and_a_record_outranks_it() {
        let layout = [
            item("a", Some("GUARD"), (0.0, 0.0)),
            item("b", Some("GUARD"), (3000.0, 0.0)),
        ];
        let mut one = element("a", Some("GUARD"), (3000.0, 0.0));
        one.source_item = Some("a".into());
        let mut two = element("b", Some("GUARD"), (0.0, 0.0));
        two.source_item = Some("b".into());
        let a = audit(&layout, &[one, two.clone()], true, &policy());
        assert_eq!(2, count(&a, VerdictKind::Moved), "two of a code swapped: moved, not missing plus extra");
        assert!(a.verdicts.iter().all(|v| v.paired_by == Some(PairedBy::SourceId)));
        // A ledger record for the same item wins over the id.
        let mut recorded = element("z", Some("GUARD"), (0.0, 0.0));
        recorded.placed_item = Some("a".into());
        let a = audit(&layout, &[recorded, two], true, &policy());
        let of_a = a.verdicts.iter().find(|v| v.item_id.as_deref() == Some("a")).unwrap();
        assert_eq!(Some(PairedBy::Ledger), of_a.paired_by);
    }

    #[test]
    fn the_only_item_and_the_only_element_of_a_code_pair_at_any_distance_and_say_how() {
        let layout = [item("a", Some("BED"), (0.0, 0.0))];
        let found = [element("far", Some("BED"), (4000.0, 0.0))];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(vec![(VerdictKind::Moved, Some("a"), Some("far"))], kinds(&a));
        let v = &a.verdicts[0];
        assert_eq!(Some(PairedBy::Count), v.paired_by, "an inference from the count, said so");
        assert!((v.distance_mm.unwrap() - 4000.0).abs() < 1e-9);
        // A pair made by place says nothing of the sort.
        let near = audit(&layout, &[element("e", Some("BED"), (40.0, 0.0))], true, &policy());
        assert_eq!(None, near.verdicts[0].paired_by);
        // And one with no place to measure from is not paired.
        let mut nowhere = element("e", Some("BED"), (0.0, 0.0));
        nowhere.centre = None;
        let a = audit(&layout, &[nowhere], true, &policy());
        assert_eq!(0, count(&a, VerdictKind::Moved));
    }

    #[test]
    fn a_missing_chair_and_a_moved_desk_are_told_apart_by_count() {
        // The BED 01 test: the desk moved far (one desk each side), the chair is gone (one in the layout, none in the room).
        let layout = [
            item("chair", Some("CHAIR"), (0.0, 0.0)),
            item("desk", Some("DESK"), (1000.0, 0.0)),
        ];
        let found = [element("desk2", Some("DESK"), (5000.0, 2000.0))];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(1, count(&a, VerdictKind::Moved));
        assert_eq!(1, count(&a, VerdictKind::Missing));
        assert_eq!(0, count(&a, VerdictKind::Extra));
    }

    #[test]
    fn more_elements_than_items_of_a_code_is_surplus_and_a_code_the_layout_lacks_is_foreign() {
        let layout = [item("a", Some("GUARD"), (0.0, 0.0))];
        let found = [
            element("g1", Some("GUARD"), (0.0, 0.0)),
            element("g2", Some("GUARD"), (1000.0, 0.0)),
            element("chair", Some("CHAIR"), (2000.0, 0.0)),
        ];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(1, count(&a, VerdictKind::InPlace));
        assert_eq!(1, count(&a, VerdictKind::Surplus), "two guards where the layout has one");
        assert_eq!(1, count(&a, VerdictKind::Foreign), "not in code: not the blueprint's");
        assert_eq!(0, count(&a, VerdictKind::Missing));
    }

    #[test]
    fn another_code_standing_where_an_item_should_is_one_substitution_not_a_missing_and_a_foreign() {
        let layout = [item("a", Some("BED"), (0.0, 0.0))];
        let found = [element("e", Some("SOFA"), (2.0, 0.0))];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(vec![(VerdictKind::Substituted, Some("a"), Some("e"))], kinds(&a));
        // Not within the place tolerance: two separate findings.
        let a = audit(&layout, &[element("e", Some("SOFA"), (300.0, 0.0))], true, &policy());
        assert_eq!(1, count(&a, VerdictKind::Missing));
        assert_eq!(1, count(&a, VerdictKind::Foreign));
    }

    #[test]
    fn two_items_of_one_code_pair_by_smallest_total_distance_not_greedy_nearest() {
        // Items at 0 and 100; elements at 60 and 160. The single nearest pair is (100, 60) at 40, which would
        // leave (0, 160) at 160 -- a total of 200. The best pairing is (0, 60) and (100, 160): 120.
        let layout = [item("a", Some("C"), (0.0, 0.0)), item("b", Some("C"), (100.0, 0.0))];
        let found = [
            element("e60", Some("C"), (60.0, 0.0)),
            element("e160", Some("C"), (160.0, 0.0)),
        ];
        let a = audit(&layout, &found, true, &policy());
        let pair =
            |item: &str| a.verdicts.iter().find(|v| v.item_id.as_deref() == Some(item)).unwrap().element_id.clone();
        assert_eq!(Some("e60".to_string()), pair("a"));
        assert_eq!(Some("e160".to_string()), pair("b"));
    }

    #[test]
    fn a_swap_is_found_when_the_elements_are_the_items_the_other_way_round() {
        let layout = [
            item("left", Some("C"), (0.0, 0.0)),
            item("right", Some("C"), (1000.0, 0.0)),
        ];
        let found = [
            element("p", Some("C"), (1000.0, 0.0)),
            element("q", Some("C"), (0.0, 0.0)),
        ];
        let a = audit(&layout, &found, true, &policy());
        assert_eq!(2, count(&a, VerdictKind::InPlace), "same code, so which is which does not matter");
    }

    #[test]
    fn more_items_than_elements_leaves_the_far_item_missing() {
        let layout = [item("a", Some("C"), (0.0, 0.0)), item("b", Some("C"), (3000.0, 0.0))];
        let a = audit(&layout, &[element("e", Some("C"), (3010.0, 0.0))], true, &policy());
        assert_eq!(
            vec![
                (VerdictKind::Moved, Some("b"), Some("e")),
                (VerdictKind::Missing, Some("a"), None)
            ],
            kinds(&a),
            "the element belongs to the item it is near, so the other is the one missing"
        );
    }

    #[test]
    fn an_element_with_no_position_is_never_paired() {
        let layout = [item("a", Some("C"), (0.0, 0.0))];
        let mut lost = element("e", Some("C"), (0.0, 0.0));
        lost.centre = None;
        let a = audit(&layout, &[lost], true, &policy());
        assert_eq!(1, count(&a, VerdictKind::Missing));
        assert_eq!(1, count(&a, VerdictKind::Extra));
    }

    #[test]
    fn a_pair_carries_where_the_origin_was_read_and_its_offset_from_the_middle() {
        // The element's origin is 300 mm ahead of its middle and 100 mm to its left; it faces +y.
        let layout = [item("a", Some("BED"), (0.0, 0.0))];
        let mut bed = element("e", Some("BED"), (40.0, 0.0));
        bed.facing = Some((0.0, 1.0));
        bed.insertion = Some((40.0 - 100.0, 300.0));
        let a = audit(&layout, &[bed], true, &policy());
        let v = &a.verdicts[0];
        assert_eq!(Some((-60.0, 300.0)), v.seen_mm);
        let o = v.origin_mm.unwrap();
        assert!((o[0] - 300.0).abs() < 1e-9 && (o[1] - 100.0).abs() < 1e-9, "{o:?}");
        // Without an origin or a facing there is no offset to hand on.
        let mut plain = element("e", Some("BED"), (40.0, 0.0));
        plain.facing = None;
        plain.insertion = Some((0.0, 0.0));
        let a = audit(&layout, &[plain], true, &policy());
        assert_eq!(None, a.verdicts[0].origin_mm);
        assert_eq!(Some((0.0, 0.0)), a.verdicts[0].seen_mm, "where it was read is still known");
    }

    /// A line based pair is compared end by end: the same middle with a shorter line is moved, not in place.
    #[test]
    fn test_a_line_is_compared_by_its_ends() {
        let on_level = Hosting {
            placement_type: Some("CurveBased".to_string()),
            host_kind: Some("Levels".to_string()),
            face_hosted: false,
        };
        assert_eq!(supported(Some(&on_level)), Support::Yes);
        let mut on_wall = on_level.clone();
        on_wall.host_kind = Some("Walls".to_string());
        assert_eq!(supported(Some(&on_wall)), Support::No(Unsupported::Placement));

        let mut wanted = item("a", Some("RAIL"), (0.0, 0.0));
        wanted.ends = Some([(-100.0, 0.0), (100.0, 0.0)]);
        let mut found = element("1", Some("RAIL"), (0.0, 0.0));
        found.ends = Some([(-100.0, 0.0), (100.0, 0.0)]);
        let same = audit(&[wanted.clone()], &[found.clone()], true, &policy());
        assert_eq!(1, count(&same, VerdictKind::InPlace));
        found.ends = Some([(-40.0, 0.0), (40.0, 0.0)]);
        let shorter = audit(&[wanted], &[found], true, &policy());
        assert_eq!(1, count(&shorter, VerdictKind::Moved));
        assert_eq!(Some(60.0), shorter.verdicts[0].distance_mm);
    }
}
