//! XP2 FeatureGenerator places vegetation and reefs before wonders, then
//! returns to the remaining bare land for oases and geothermal fissures.
use super::landscape::neighbors;
use crate::WorldMut;
use crate::state::Board;
use c6_core::{EntityId, PlotId, StockRng};
use c6_rules::{Feature, Terrain};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Rainfall {
    Arid,
    #[default]
    Standard,
    Wet,
    Random,
}

impl Rainfall {
    pub(super) fn level(self, w: &mut WorldMut) -> u32 {
        match self {
            Self::Arid => 0,
            Self::Standard => 1,
            Self::Wet => 2,
            Self::Random => w.draw_map(3),
        }
    }
}

fn bare(b: &Board, p: PlotId) -> bool {
    b.feature(p) == Feature::None
        && b.natural_wonder(p).is_none()
        && b.terrain(p) != Terrain::Mountain
}

fn dry(b: &Board, p: PlotId) -> bool {
    !b.has_any_river(p) && !neighbors(b, p).any(|q| b.has_any_river(q))
}

fn spread(b: &Board, p: PlotId, f: Feature, rng: &mut StockRng) -> bool {
    let score = match neighbors(b, p).filter(|&q| b.feature(q) == f).count() {
        0 => 300,
        1 => 350,
        2 | 3 => 450,
        4 => 250,
        _ => 100,
    };
    rng.below(450) <= score
}

#[derive(Default)]
struct Share {
    placed: u32,
    eligible: u32,
}

impl Share {
    fn allows(&self, percent: u32) -> bool {
        self.eligible != 0 && self.placed * 100 <= self.eligible * percent
    }
}

pub(super) struct Land {
    count: u32,
    rainfall: u32,
}
pub(super) fn vegetation(w: &mut WorldMut<'_>, rainfall: u32) -> Land {
    let mut rng = w.state().rng().map;
    let height = u32::from(w.state().board().geometry().height());
    let equator = height.div_ceil(2);
    let mut marsh = Share::default();
    let mut reefs = Share::default();
    let mut jungle = Share::default();
    let mut forests = 0;
    for p in (0..w.state().board().plot_count()).map(PlotId::from_index) {
        let b = w.state().board();
        if !bare(b, p) {
            continue;
        }
        let t = b.terrain(p);
        let y = u32::from(b.geometry().coord(p).y);
        let dy = y.abs_diff(equator);
        if t.is_water() {
            if t == Terrain::Coast
                && dry(b, p)
                && f64::from((2 * y).abs_diff(height)) / f64::from(height) < 0.78 * 0.9
            {
                reefs.eligible += 1;
                if reefs.allows(9) {
                    let score = dy * 3
                        + match neighbors(b, p)
                            .filter(|&q| b.feature(q) == Feature::Reef)
                            .count()
                        {
                            0 => 100,
                            1 => 125,
                            2 => 150,
                            3 | 4 => 175,
                            _ => 10000,
                        };
                    if rng.below(200) >= score {
                        w.set_feature(p, Feature::Reef);
                        reefs.placed += 1;
                    }
                }
            }
            continue;
        }
        marsh.eligible += 1;
        let hills = b.is_hills(p);
        if t == Terrain::Grassland
            && !hills
            && marsh.allows(1 + 2 * rainfall)
            && spread(b, p, Feature::Marsh, &mut rng)
        {
            marsh.placed += 1;
            w.set_feature(p, Feature::Marsh);
            continue;
        }
        if matches!(t, Terrain::Grassland | Terrain::Plains) && dy * 9 <= height {
            jungle.eligible += 1;
            if jungle.allows(36 + 4 * rainfall) && spread(b, p, Feature::Rainforest, &mut rng) {
                jungle.placed += 1;
                w.set_feature(p, Feature::Rainforest);
                w.set_terrain(p, Terrain::Plains, hills);
                continue;
            }
        }
        if matches!(t, Terrain::Grassland | Terrain::Plains | Terrain::Tundra)
            && forests * 100 <= marsh.eligible * (14 + 4 * rainfall)
            && spread(b, p, Feature::Woods, &mut rng)
        {
            forests += 1;
            w.set_feature(p, Feature::Woods);
        }
    }
    w.set_map_rng(rng);
    Land {
        count: marsh.eligible,
        rainfall,
    }
}
pub(super) fn boundary_distance(b: &Board, p: PlotId) -> Option<u32> {
    let c = b.continent(p);
    if c == 0 || b.terrain(p).is_water() {
        return None;
    }
    let g = b.geometry();
    g.neighborhood(p, 3)
        .find(|&q| b.continent(q) != c && !b.terrain(q).is_water())
        .map(|q| g.distance(p, q))
}

fn oasis(b: &Board, p: PlotId) -> bool {
    b.terrain(p) == Terrain::Desert
        && !b.is_hills(p)
        && !b.is_coastal_land(p)
        && dry(b, p)
        && neighbors(b, p).all(|q| {
            matches!(b.feature(q), Feature::None | Feature::Lake) && b.natural_wonder(q).is_none()
        })
}

pub(super) fn fissures(w: &mut WorldMut<'_>, land: Land) {
    if land.count == 0 {
        return;
    }
    let mut rng = w.state().rng().map;
    let mut oases = Share {
        eligible: land.count,
        placed: 0,
    };
    let mut border = Vec::new();
    let mut other = Vec::new();
    for p in (0..w.state().board().plot_count()).map(PlotId::from_index) {
        let b = w.state().board();
        if !bare(b, p) || b.terrain(p).is_water() {
            continue;
        }
        if oases.allows(land.rainfall) && oasis(b, p) && rng.below(4) == 1 {
            w.set_feature(p, Feature::Oasis);
            oases.placed += 1;
        } else if boundary_distance(b, p).is_some() {
            border.push(p);
        } else {
            other.push(p);
        }
    }
    let mut need = land.count.div_ceil(200) as usize;
    for mut pool in [border, other] {
        if need == 0 {
            break;
        }
        rng.shuffle_table(&mut pool);
        for &p in pool.iter().take(need) {
            w.set_feature(p, Feature::GeothermalFissure);
        }
        need = need.saturating_sub(pool.len());
    }
    w.set_map_rng(rng);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameState;

    #[test]
    fn stock_lua_rainfall_counts_plot_checksum_and_final_stream() {
        use Rainfall::*;
        // The XP2 FeatureGenerator ran on this same synthetic geography,
        // after floodplains and ice, with no intervening wonder placements.
        for (rainfall, seed, calls, sum, counts) in [
            (Arid, 190582127, 266, 69202, [61, 35, 5, 1, 3, 3]),
            (Standard, 1497722409, 296, 88704, [79, 38, 13, 5, 3, 3]),
            (Wet, 3181237279, 346, 120575, [96, 41, 22, 9, 3, 3]),
            (Random, 2773692779, 302, 90994, [79, 38, 13, 5, 3, 3]),
        ] {
            let mut state = GameState::new(
                Board::new(32, 20, true, Terrain::Coast),
                crate::GameSettings {
                    map_seed: 17,
                    turn_limit: 100,
                    ..Default::default()
                },
            );
            let before = state.rng().gameplay;
            let mut context = crate::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            for i in 0..640 {
                let p = PlotId::from_index(i);
                let x = i % 32;
                if (3..17).contains(&(i / 32)) {
                    let (t, h) = if i % 31 == 0 {
                        (Terrain::Mountain, false)
                    } else if (5..=11).contains(&x) {
                        (Terrain::Desert, false)
                    } else {
                        (
                            [
                                Terrain::Grassland,
                                Terrain::Plains,
                                Terrain::Tundra,
                                Terrain::Grassland,
                                Terrain::Plains,
                                Terrain::Grassland,
                            ][i % 6],
                            matches!(i % 6, 3 | 4),
                        )
                    };
                    w.set_terrain(p, t, h);
                    w.set_continent(p, if x < 16 { 1 } else { 2 });
                }
            }
            let level = rainfall.level(&mut w);
            let land = vegetation(&mut w, level);
            fissures(&mut w, land);
            let b = state.board();
            let mut totals = [0; Feature::COUNT];
            let mut checksum = 0;
            for p in (0..640).map(PlotId::from_index) {
                let f = b.feature(p);
                if f == Feature::Rainforest {
                    assert_eq!(b.terrain(p), Terrain::Plains);
                }
                if f == Feature::GeothermalFissure {
                    assert!(boundary_distance(b, p).is_some());
                }
                totals[f as usize] += 1;
                checksum += (1 + p.index()) * (f as usize);
            }
            assert_eq!(
                [1, 2, 3, 6, 7, 11].map(|i| totals[i]),
                counts,
                "{rainfall:?}"
            );
            assert_eq!(checksum, sum);
            assert_eq!(state.rng().gameplay, before);
            assert_eq!(
                (state.rng().map.seed(), state.rng().map.call_count()),
                (seed, calls)
            );
        }
    }
}
