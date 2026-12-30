//! XP2 StartPositioner scores the individual plot before assigning
//! rectangular regions and applying the edge and distance penalties.
use super::Region;
use c6_core::{EntityId, PlotId};
use c6_rules::{CompiledRules, Era, Feature, ResourceClass, Terrain};
use crate::state::GameState;

pub(super) fn base(r: &CompiledRules, s: &GameState, p: PlotId) -> u32 {
    let b = s.board();
    let t = b.terrain(p);
    if matches!(t, Terrain::Snow | Terrain::Mountain) {
        return 0;
    }
    let mut score = if t == Terrain::Tundra { -5 } else { 0 };
    if b.has_fresh_water(p) {
        score += 2;
    }
    if b.has_any_river(p) {
        score += 1;
    }
    let mut wonder = false;
    for n in b
        .geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if b.feature(n) == Feature::Ice {
            return 0;
        }
        wonder |= b.natural_wonder(n).is_some();
        score += i32::from(b.terrain(n) == Terrain::Mountain);
    }
    score += i32::from(wonder);

    if let Some(k) = b.resource(p) {
        let d = r.resource(k);
        score += match d.class {
            ResourceClass::Luxury => 5,
            ResourceClass::Strategic => {
                let tech = d.reveal_tech.map_or(Era::Ancient, |k| r.tech(k).era);
                let civic = d.reveal_civic.map_or(Era::Ancient, |k| r.civic(k).era);
                i32::from((tech.max(civic) as u8).abs_diff(s.start_era() as u8) <= 1) * 5
            }
            _ => 0,
        };
    }
    {
        let y = yields(r, s, p);
        score += (y.gold + 2 * (y.food + y.production + y.science + y.culture + y.faith)) / 100;
    }
    score.max(0) as u32
}

pub(super) fn weighted(
    s: &GameState,
    base: u32,
    p: PlotId,
    major: Option<&Region>,
    starts: &[PlotId],
    check_others: bool,
) -> u32 {
    let g = s.board().geometry();
    let mut penalty = 0;
    if let Some(r) = major {
        let c = g.coord(p);
        let (x, y) = (i32::from(c.x), i32::from(c.y));
        // The stock chopped-edge tests use Y even on east and west edges.
        if (r.chopped[0] && y - 4 < r.west)
            || (r.chopped[1] && y + 4 > r.east)
            || (r.chopped[2] && y - 4 < r.south)
            || (r.chopped[3] && y + 4 > r.north)
        {
            return 0;
        }
        if check_others {
            let (cx, cy) = ((r.west + r.east) / 2, (r.south + r.north) / 2);
            if cx == r.east || cy == r.north {
                return 0;
            }
            penalty = (10 * (x - cx) / (r.east - cx)).unsigned_abs()
                + (10 * (y - cy) / (r.north - cy)).unsigned_abs();
        }
    }
    if check_others {
        let mut max = 0;
        let mut zone = 6;
        for &other in starts {
            if major.is_none() {
                zone /= 2;
            }
            let distance = g.distance(p, other);
            if distance < zone {
                return 0;
            }
            max = max.max(match distance - zone {
                0 => 75,
                1 => 50,
                2 => 25,
                _ => 0,
            });
        }
        penalty += max;
    }
    base * 100u32.saturating_sub(penalty) / 100
}

pub(super) fn yields(r: &CompiledRules, s: &GameState, p: PlotId) -> c6_core::Yields {
    let b = s.board();
    if b.blocked_feature(p) || b.terrain(p) == Terrain::Mountain {
        return c6_core::Yields::ZERO;
    }
    let mut y = crate::economy::plot_yields(r, s, p, None);
    // No observer means all resources are visible to the positioner.
    if let Some(k) = b.resource(p) {
        let d = r.resource(k);
        if d.reveal_tech.is_some() || d.reveal_civic.is_some() {
            y += d.yields;
        }
    }
    y
}
