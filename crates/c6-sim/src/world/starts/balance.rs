//! AssignStartingPlots applies these adjustments between the major bias
//! lottery and registering major starts, in original region choice order.
use super::{CompiledRules, PlotId, StockIds, WorldMut, around, fertility};
use crate::world::can_place_resource;
use c6_core::ResourceKind;
use c6_rules::{ResourceClass, resources::Distribution};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartPosition {
    Balanced,
    #[default]
    Standard,
    Legendary,
}

fn remove(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    // Despite its name __RemoveBonus examines every resource hash,
    // by database order, then by column. The first match ends the scan.
    let b = w.state().board();
    let q = r
        .distribution
        .iter()
        .find_map(|d| around(b, p, 3, 3).find(|&q| b.resource(q) == Some(d.kind)));
    if let Some(q) = q {
        w.set_resource(q, ResourceKind::NONE);
    }
}

fn place(w: &mut WorldMut<'_>, p: PlotId, d: Distribution, range: i32) -> bool {
    let q = around(w.state().board(), p, range, range)
        .find(|&q| q != p && can_place_resource(w.state(), q, d));
    if let Some(q) = q {
        w.set_resource(q, d.kind);
        true
    } else {
        false
    }
}

fn strategic(r: &CompiledRules, ids: StockIds, w: &mut WorldMut<'_>, p: PlotId) {
    // The Lua balance pass uses the Resources.RevealedEra column, not
    // the tech/civic calculation used for regional fertility. Its search
    // compares hashes to indices, so existing copies do not veto attempts.
    let start = w.state().start_era() as u8 + 1;
    for (kind, era) in [
        (ids.aluminum, 6),
        (ids.coal, 5),
        (ids.horses, 1),
        (ids.iron, 2),
        (ids.niter, 3),
        (ids.oil, 6),
        (ids.uranium, 7),
    ] {
        if start.abs_diff(era) > 1 {
            continue;
        }
        if let Some(&d) = r.distribution.iter().find(|d| d.kind == kind)
            && !place(w, p, d, 2)
        {
            place(w, p, d, 3);
        }
    }
}

fn bonus(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) -> bool {
    // XP2 repeats *each* bonus once for every TypeTags row referencing
    // *any* resource. On the installed rules this means 93 copies each.
    // A stable removal shuffle keeps equal copies contiguous. Draw from
    // their counts and retain only each type's first appearance, since
    // repeated attempts cannot change legality before the first success.
    let types: Vec<_> = r
        .distribution
        .iter()
        .copied()
        .filter(|d| r.resource(d.kind).class == ResourceClass::Bonus)
        .collect();
    const COPIES: usize = 93;
    let mut counts = vec![COPIES; types.len()];
    let mut order = Vec::with_capacity(types.len());
    let rng = w.map_rng();
    for left in (1..=types.len() * COPIES).rev() {
        let mut draw = rng.draw_index(left);
        if order.len() == types.len() {
            continue;
        }
        for (i, count) in counts.iter_mut().enumerate() {
            if draw < *count {
                if *count == COPIES {
                    order.push(types[i]);
                }
                *count -= 1;
                break;
            }
            draw -= *count;
        }
    }
    order.into_iter().any(|d| place(w, p, d, 2))
}

pub(super) fn apply(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    plots: &[PlotId],
    mode: StartPosition,
) {
    if mode == StartPosition::Standard {
        return;
    }
    if mode == StartPosition::Balanced {
        for &p in plots {
            remove(r, w, p);
            strategic(r, ids, w, p);
        }
    }
    let (mut remaining, mut luxuries) = (5i32, 3i32);
    for &p in plots {
        if mode == StartPosition::Legendary {
            strategic(r, ids, w, p);
        }
        let b = w.state().board();
        let divide = around(b, p, 4, 4).any(|q| b.continent(q) != b.continent(p));
        // __AddLuxury searches by hash against resource indices. It
        // always has an empty pool, leaving all unused luxury points.
        if mode == StartPosition::Balanced {
            let value = fertility::base(r, w.state(), p) as i32;
            remaining = (value - 250 * i32::from(divide)) / 75;
        } else {
            // Both counters persist across legendary starts.
            luxuries -= i32::from(divide);
            remaining += 2 * luxuries;
        }
        while remaining > 0 && bonus(r, w, p) {
            remaining -= 1;
        }
    }
}
