//! One item turned into a recipe: which edge it lies beside, how it is kept there (a fixed gap or a
//! percentage), a line-based item laid along its line, and which items follow which.

use super::*;
use crate::service::blueprint_geometry::{
    box_corners, centroid, cross, depth_at, dist, dot, inside, sub, unit, Edge, Pt,
};
use crate::service::blueprint_model::{AlongMode, BlueprintItem, Follow, ItemClass, LineEnds, OffMode, Placement};

/// One item as a recipe against `coarse`'s edges, plus the figures `find_follows` needs.
pub(in crate::service) fn place_item(
    s: SourceItem,
    origin: Pt,
    coarse: &[Pt],
    es: &[Edge],
) -> (BlueprintItem, Measured) {
    let pts: Vec<Pt> = s.footprint.iter().map(|&p| translate(p, origin)).collect();
    let c = centroid(&pts);
    let f = s.facing.map_or((1.0, 0.0), unit);
    let v = (-f.1, f.0);
    // Where the family's origin is from the middle, in the item's own frame. Only with a stated facing: without one the
    // frame is a guess, and a guessed offset would move an item by the wrong amount.
    let origin_mm = s.facing.zip(s.insertion).map(|(_, ins)| {
        let d = sub(translate(ins, origin), c);
        [dot(d, f), dot(d, (-f.1, f.0))]
    });
    let hu = pts.iter().map(|&p| dot(sub(p, c), f).abs()).fold(0.0, f64::max);
    let hv = pts.iter().map(|&p| dot(sub(p, c), v).abs()).fold(0.0, f64::max);

    let (placement, ht, hn) = locate(c, f, hu, hv, coarse, es);
    let class = if 2.0 * hu.min(hv) < WALL_DEVICE_MM {
        ItemClass::WallDevice
    } else {
        ItemClass::Free
    };
    let line = s.curve.map(|(a, b)| {
        let end = |p: Pt| locate(translate(p, origin), unit(sub(b, a)), 0.0, 0.0, coarse, es).0;
        LineEnds { start: end(a), end: end(b), height_mm: s.line_height_mm }
    });

    (
        BlueprintItem {
            id: s.id,
            family_name: s.family_name,
            type_name: s.type_name,
            category: s.category,
            class,
            excluded: false,
            placement,
            size_mm: [2.0 * hu, 2.0 * hv],
            follows: None,
            properties: s.properties,
            type_properties: s.type_properties,
            hosting: s.hosting,
            kit: s.kit,
            origin_mm,
            mirrored: s.mirrored,
            line,
            height_mm: s.height_mm,
        },
        Measured { ht, hn, corners: box_corners(c, f, hu, hv), area: 4.0 * hu * hv },
    )
}

/// Where a box centred at `c`, facing `f`, with half-extents `hu` along its facing and `hv` across it, lies against
/// `coarse`'s edges: the recipe, plus the box's half-extent along the edge (`ht`) and across it (`hn`). A point is the
/// box with no extent, which is how a line's ends are written.
pub(super) fn locate(c: Pt, f: Pt, hu: f64, hv: f64, coarse: &[Pt], es: &[Edge]) -> (Placement, f64, f64) {
    let v = (-f.1, f.0);
    // The edge it lies beside: the projection falls within the edge and the item is on
    // the room side of it (a little slack for a device sitting on the wall line).
    let beside = |i: usize| {
        let r = sub(c, es[i].a);
        let along = dot(r, es[i].t);
        (0.0..=es[i].len).contains(&along) && dot(r, es[i].n) >= -50.0
    };
    let valid: Vec<usize> = (0..es.len()).filter(|&i| beside(i)).collect();
    let off_of = |i: usize| dot(sub(c, es[i].a), es[i].n).abs();
    let corner_anchored = valid.is_empty();
    let edge = if corner_anchored {
        (0..es.len())
            .min_by(|&a, &b| segment_distance(c, &es[a]).total_cmp(&segment_distance(c, &es[b])))
            .unwrap_or(0)
    } else {
        *valid.iter().min_by(|&&a, &&b| off_of(a).total_cmp(&off_of(b))).unwrap_or(&0)
    };
    let e = es[edge];
    let r = sub(c, e.a);
    let (along, off) = (dot(r, e.t), dot(r, e.n));
    let facing_deg = cross(e.n, f).atan2(dot(e.n, f)).to_degrees();
    let depth = depth_at(coarse, edge, e.point(along, 0.0));

    // The box's half-extent along the edge and across it, exactly (a rectangle's support).
    let ht = dot(f, e.t).abs() * hu + dot(v, e.t).abs() * hv;
    let hn = dot(f, e.n).abs() * hu + dot(v, e.n).abs() * hv;
    let (gap_start, gap_end) = (along - ht, e.len - along - ht);
    let along_mode = if gap_start <= CORNER_GAP_MM && gap_start <= gap_end {
        AlongMode::FixedFromStart
    } else if gap_end <= CORNER_GAP_MM {
        AlongMode::FixedFromEnd
    } else {
        AlongMode::Percent
    };
    let off_mode = if off - hn <= WALL_GAP_MM { OffMode::Fixed } else { OffMode::Percent };
    let placement = Placement {
        edge,
        along_mm: along,
        along_mode,
        off_mm: off,
        off_mode,
        edge_len_mm: e.len,
        depth_mm: depth,
        facing_deg,
        corner_anchored,
    };
    (placement, ht, hn)
}

/// A line based item has no footprint of its own, so give it a thin one along its line, facing along it, with its origin at
/// the middle: the same record every other item is, whose size is its length and a hair's width. A footprint the export
/// did measure is kept.
pub(super) fn lay_along(s: &mut SourceItem, a: Pt, b: Pt) {
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let d = sub(b, a);
    let len = dot(d, d).sqrt();
    if len < 1.0 {
        return;
    }
    let f = unit(d);
    s.facing = Some(f);
    s.insertion = Some(mid);
    if s.footprint.len() < 3 {
        let (hu, hv) = (len / 2.0, LINE_WIDTH_MM / 2.0);
        s.footprint = box_corners(mid, f, hu, hv).to_vec();
    }
}

/// How wide the footprint drawn along a line based item is, mm: a line has none.
pub const LINE_WIDTH_MM: f64 = 20.0;

pub(in crate::service) fn segment_distance(c: Pt, e: &Edge) -> f64 {
    let t = dot(sub(c, e.a), e.t).clamp(0.0, e.len);
    dist(c, e.point(t, 0.0))
}

/// Mark each free item that sits inside another, or abuts the previous one on its edge.
/// Containment wins: a shelf in a wardrobe is the wardrobe's, not its neighbour's.
pub(in crate::service) fn find_follows(items: &mut [(BlueprintItem, Measured)]) {
    let n = items.len();
    let mut follows: Vec<Option<Follow>> = vec![None; n];
    // First containment, for every item: a run is then made only of items that are not
    // inside another, or a shelf standing between two cabinets would be taken for the
    // cabinet before the next one.
    for i in 0..n {
        if items[i].0.class != ItemClass::Free {
            continue;
        }
        // The smallest free item that wholly contains this one.
        let parent = (0..n)
            .filter(|&j| {
                j != i
                    && items[j].0.class == ItemClass::Free
                    && items[j].1.area > items[i].1.area
                    && items[i].1.corners.iter().all(|&p| inside(p, &items[j].1.corners, 5.0))
            })
            .min_by(|&a, &b| items[a].1.area.total_cmp(&items[b].1.area));
        if let Some(j) = parent {
            follows[i] = Some(Follow { item: items[j].0.id.clone(), gap_mm: 0.0, inside: true });
        }
    }
    // Then runs: the previous free, not-contained item on the same edge, if it abuts.
    for i in 0..n {
        if items[i].0.class != ItemClass::Free || follows[i].is_some() {
            continue;
        }
        let previous = (0..i).rev().find(|&j| {
            items[j].0.class == ItemClass::Free
                && follows[j].as_ref().is_none_or(|f| !f.inside)
                && items[j].0.placement.edge == items[i].0.placement.edge
        });
        if let Some(j) = previous {
            let (a, b) = (&items[j], &items[i]);
            let gap = (b.0.placement.along_mm - b.1.ht) - (a.0.placement.along_mm + a.1.ht);
            let side_by_side = (b.0.placement.off_mm - a.0.placement.off_mm).abs() < a.1.hn + b.1.hn;
            if gap.abs() <= RUN_GAP_MM && side_by_side {
                follows[i] = Some(Follow { item: a.0.id.clone(), gap_mm: gap, inside: false });
            }
        }
    }
    for (item, f) in items.iter_mut().zip(follows) {
        item.0.follows = f;
    }
}
