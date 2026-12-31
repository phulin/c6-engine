use super::StartPosition;
use super::{
    Board, CompiledRules, EntityId, Feature, PlotId, Region, Terrain, WorldMut, around, fertility,
    neighbors,
};
use c6_core::ResourceKind;
use c6_rules::ResourceClass;

fn impassable(b: &Board, p: PlotId) -> bool {
    b.terrain(p) == Terrain::Mountain || b.blocked_feature(p)
}

fn surroundings(b: &Board, p: PlotId, minor: bool, mode: StartPosition, water_map: bool) -> bool {
    let g = b.geometry();
    let margin = if minor {
        0
    } else {
        (15 * u32::from(g.height())).div_ceil(100) as u16
    };
    if g.coord(p).y <= margin || g.coord(p).y > g.height() - margin {
        return false;
    }
    let mut snow = usize::from(b.terrain(p) == Terrain::Snow);
    let mut desert = usize::from(b.terrain(p) == Terrain::Desert);
    let (mut water, mut blocked) = (0, 0);
    for n in neighbors(b, p) {
        blocked += usize::from(impassable(b, n));
        water += usize::from(b.terrain(n).is_water());
        snow += usize::from(b.terrain(n) == Terrain::Snow);
        desert += usize::from(b.terrain(n) == Terrain::Desert);
    }
    let strict = usize::from(!minor && mode == StartPosition::Balanced);
    let extra = 2 * usize::from(minor);
    blocked < 2 + if water_map { 2 * extra } else { extra } - strict
        && (water_map || water + blocked < 4 + extra - strict)
        && water < 3 + extra - strict
        && if minor {
            snow <= 2
        } else {
            desert <= 2 - strict && snow <= 1 - strict
        }
}

fn checks(
    r: &CompiledRules,
    b: &Board,
    p: PlotId,
    majors: &[PlotId],
    minors: Option<&[PlotId]>,
    luxury: bool,
    mode: StartPosition,
    water_map: bool,
) -> Option<u8> {
    let class = |q| b.resource(q).map(|k| r.resource(k).class);
    let too_close = |starts: &[PlotId], distance| {
        starts
            .iter()
            .any(|&q| b.geometry().distance(p, q) <= distance)
    };
    if impassable(b, p) {
        return Some(0);
    }
    if b.terrain(p).is_water() {
        return Some(1);
    }
    let minor = minors.is_some();
    if too_close(majors, if minor { 6 - u32::from(water_map) } else { 10 }) {
        return Some(2);
    }
    if let Some(others) = minors {
        if too_close(others, 5) {
            return Some(3);
        }
    } else {
        if luxury && !around(b, p, 2, 2).any(|q| class(q) == Some(ResourceClass::Luxury)) {
            return Some(3);
        }
        if !b.has_fresh_water(p) && !b.is_coastal_land(p) {
            return Some(if luxury { 4 } else { 3 });
        }
    }
    let k = if minor { 4 } else { 5 };
    if !surroundings(b, p, minor, mode, water_map) {
        return Some(k);
    }
    let distance = if minor { 3 } else { 2 };
    if mode != StartPosition::Legendary
        && around(b, p, distance, distance).any(|q| b.natural_wonder(q).is_some())
    {
        return Some(k + 1);
    }
    if class(p).is_some_and(|c| c != ResourceClass::Bonus) {
        return Some(k + 2);
    }
    if b.feature(p) == Feature::Oasis {
        return Some(k + 3);
    }
    None
}

pub(super) struct Selection {
    pub plot: PlotId,
    pub accepted: bool,
}
pub(super) fn choose(
    w: &mut WorldMut<'_>,
    region: &Region,
    area: &[usize],
    scores: &[u32],
    majors: &[PlotId],
    minors: Option<&[PlotId]>,
    luxury: bool,
    mode: StartPosition,
    water_map: bool,
) -> Option<Selection> {
    let r = w.rules();
    let s = w.state();
    let b = s.board();
    let mut plots: Vec<_> = region
        .plots(b, area)
        .map(|p| {
            let value = scores[p.index()];
            let score = if minors.is_some() {
                value
            } else {
                fertility::weighted(s, value, p, Some(region), &[], true)
            };
            (p, score)
        })
        .collect();
    super::super::rank(&mut plots);
    let mut best = plots.first()?.0;
    let mut stage = 0;
    for (p, _) in plots {
        if let Some(n) = checks(r, b, p, majors, minors, luxury, mode, water_map) {
            if n > stage {
                best = p;
                stage = n;
            }
        } else {
            if b.resource(p).is_some() {
                w.set_resource(p, ResourceKind::NONE);
            }
            return Some(Selection {
                plot: p,
                accepted: true,
            });
        }
    }
    // Fallbacks keep the first candidate that passed the most checks.
    // No resources are removed or added when all candidates failed.
    Some(Selection {
        plot: best,
        accepted: false,
    })
}

pub(super) fn boost(w: &mut WorldMut<'_>, p: PlotId) {
    let r = w.rules();
    let b = w.state().board();
    let (mut food, mut prod, mut max_food, mut max_prod) = (0, 0, 0, 0);
    for n in neighbors(b, p) {
        let y = fertility::yields(w.state(), n);
        food += y.food;
        prod += y.production;
        max_food = max_food.max(y.food);
        max_prod = max_prod.max(y.production);
    }
    let adjacent = b.geometry().neighbors_raw(p);
    if food < 700 || max_food < 300 {
        // __AddFood compares a resource index with a hash. Its pool is
        // empty on the stock data, but the direction is still sampled.
        w.draw_map(6);
    }
    if prod < 500 || max_prod < 200 {
        let start = w.draw_map_index(6);
        for i in 0..6 {
            let Some(q) = adjacent[(start + i) % 6].into_option() else {
                continue;
            };
            let mut pool = [
                ResourceKind::Copper,
                ResourceKind::Deer,
                ResourceKind::Stone,
            ];
            w.shuffle_map_table(&mut pool);
            for k in pool {
                if let Some(&d) = r.distribution.iter().find(|d| d.kind == k)
                    && super::super::can_place_resource(w.state(), q, d)
                {
                    w.set_resource(q, k);
                    return;
                }
            }
        }
    }
}
