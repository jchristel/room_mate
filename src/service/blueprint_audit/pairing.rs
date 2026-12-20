//! How items and elements are paired: the kit comparison of a matched host, the assignment of the items of one code to
//! the elements of that code by cost, and the place, code and substitution passes that turn pairs into verdicts.

use std::collections::BTreeSet;

use roommate_shared::settings::BlueprintAuditPolicy;

use super::model::*;
use super::verdicts::{origin_of, unmatched_item, verdict_for_element};
use crate::service::blueprint_geometry::Pt;
use crate::service::blueprint_model::KitPart;

/// The parts one list has and the other lacks, as multisets: two of the same part against one is one part short.
pub(super) fn multiset_difference(a: &[KitPart], b: &[KitPart]) -> Vec<KitPart> {
    let mut left: Vec<&KitPart> = b.iter().collect();
    let mut out = Vec::new();
    for part in a {
        if let Some(at) = left.iter().position(|q| *q == part) {
            left.swap_remove(at);
        } else {
            out.push(part.clone());
        }
    }
    out
}

pub(super) fn compare_kit(layout: Option<&[KitPart]>, element: Option<&[KitPart]>) -> (KitState, Option<KitDiff>) {
    let (Some(want), Some(have)) = (layout, element) else {
        return (KitState::Unknown, None);
    };
    let (missing, extra) = (multiset_difference(want, have), multiset_difference(have, want));
    if missing.is_empty() && extra.is_empty() {
        (KitState::Same, None)
    } else {
        (KitState::Differs, Some(KitDiff { missing, extra }))
    }
}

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
pub(super) fn pair_one_code(items: &[&Layout], found: &[&Element], cap: f64) -> (Vec<Option<usize>>, Vec<bool>) {
    let mut pairing: Vec<Option<usize>> = vec![None; items.len()];
    let mut recorded = vec![false; items.len()];
    let mut claimed = vec![false; found.len()];
    for (i, l) in items.iter().enumerate() {
        let nearest = (0..found.len())
            .filter(|&j| !claimed[j] && found[j].centre.is_some() && found[j].placed_item.as_deref() == Some(&l.id))
            .min_by(|&a, &b| centre_distance(l, found[a]).total_cmp(&centre_distance(l, found[b])));
        if let Some(j) = nearest {
            pairing[i] = Some(j);
            recorded[i] = true;
            claimed[j] = true;
        }
    }
    let rest_items: Vec<usize> = (0..items.len()).filter(|&i| !recorded[i]).collect();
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
            if d > policy.near_tolerance_mm && !by_count && !recorded[i] {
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
            v.paired_by = if recorded[i] {
                Some(PairedBy::Ledger)
            } else {
                (by_count && centre_distance(l, es[j]) > policy.near_tolerance_mm).then_some(PairedBy::Count)
            };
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
