//! XP2 first reshapes continent boundaries, then proportionally distributes
//! any outstanding volcanoes across the remaining inland mountain groups.
use super::super::{features::boundary_distance, landscape::neighbors};
use crate::WorldMut;
use c6_core::{EntityId, PlotId};
use c6_rules::{Feature, Terrain};

/// The Lua table is populated with ascending zero-based IDs, including
/// continents with no eligible mountains. Its pairs traversal visits the
/// dense prefix before the occupied hash slots. IDs are unique.
fn order(ids: Vec<usize>) -> Vec<usize> {
    let mut prefix = Vec::new();
    let mut limit = 0;
    let mut slots = Vec::<Option<usize>>::new();
    for (n, &id) in ids.iter().enumerate() {
        if id > 0 && id <= limit {
            prefix.push(id);
            continue;
        }
        let mut pending = vec![id];
        if slots.iter().all(Option::is_some) {
            let mut capacity = 1;
            limit = 0;
            while capacity / 2 <= n {
                let count = ids[..=n]
                    .iter()
                    .filter(|&&k| k > 0 && k <= capacity)
                    .count();
                if count > capacity / 2 {
                    limit = capacity;
                }
                capacity *= 2;
            }
            prefix = ids[..=n]
                .iter()
                .copied()
                .filter(|k| (1..=limit).contains(k))
                .collect();
            pending.extend(slots.into_iter().flatten());
            let missing = n + 1 - prefix.len();
            slots = vec![
                None;
                if missing == 0 {
                    0
                } else {
                    missing.next_power_of_two()
                }
            ];
        }
        for key in pending.into_iter().rev() {
            if prefix.contains(&key) {
                continue;
            }
            let mask = slots.len() - 1;
            let home = key & mask;
            let Some(previous) = slots[home] else {
                slots[home] = Some(key);
                continue;
            };
            let free = slots.iter().rposition(Option::is_none).unwrap();
            if previous & mask == home {
                slots[free] = Some(key);
            } else {
                slots[home] = Some(key);
                slots[free] = Some(previous);
            }
        }
    }
    prefix.extend(slots.into_iter().flatten());
    prefix
}

pub(super) fn place(world: &mut WorldMut<'_>, bases: &[Terrain], age: i32) {
    let mut rng = world.state().rng().map;
    let b = world.state().board();
    let g = b.geometry();
    let w = usize::from(g.width());
    let h = usize::from(g.height());
    let mut names = Vec::new();
    let mut land = Vec::new();
    let mut count = 0;
    for x in 0..w {
        for y in 0..h {
            let p = PlotId::from_index(y * w + x);
            let c = usize::from(b.continent(p));
            if c > 0 && !names.contains(&(c - 1)) {
                names.push(c - 1);
            }
            if b.terrain(p).is_water() {
                continue;
            }
            let distance = boundary_distance(b, p);
            count += usize::from(distance.is_some());
            land.push((p, distance));
        }
    }
    if land.is_empty() {
        return;
    }
    names.sort_unstable();
    let desired = land.len() as f64 / f64::from((8 - age) * 50);
    let per = count as f64 / (desired * 2. / 3.);
    let mut inland = vec![Vec::new(); names.last().copied().unwrap_or(0) + 1];
    let mut volcanoes = Vec::new();
    for (p, distance) in land {
        let b = world.state().board();
        let mountains = neighbors(b, p)
            .filter(|&q| b.terrain(q) == Terrain::Mountain)
            .count();
        if mountains == 6 || volcanoes.iter().any(|&q| b.geometry().distance(p, q) <= 3) {
            continue;
        }
        let Some(r) = distance else {
            if b.terrain(p) == Terrain::Mountain
                && matches!(mountains, 0 | 2 | 3)
                && b.continent(p) > 0
            {
                inland[b.continent(p) as usize - 1].push(p);
            }
            continue;
        };
        let i = r as usize - 1;
        if rng.below((per * [0.7, 1., 1.5][i]) as u32) == 0 {
            world.set_terrain(p, Terrain::Mountain, false);
            world.set_feature(p, Feature::Volcano);
            volcanoes.push(p);
        } else if rng.below(100) < [42, 24, 6][i] {
            // The exclusion radius above also excludes adjacent volcanoes.
            world.set_terrain(p, Terrain::Mountain, false);
        } else if rng.below(100) < [50, 40, 30][i] {
            world.set_terrain(p, bases[p.index()], true);
        }
    }
    let remaining = desired - volcanoes.len() as f64;
    let total = inland.iter().map(Vec::len).sum::<usize>();
    if total > 0 && remaining > 0. {
        for key in order(names) {
            let pool = &mut inland[key];
            let requested = (remaining * pool.len() as f64 / total as f64).ceil() as usize;
            let goal = volcanoes.len() + requested;
            rng.shuffle_table(pool);
            for &p in pool.iter() {
                let b = world.state().board();
                if volcanoes.iter().any(|&q| b.geometry().distance(p, q) <= 4) {
                    continue;
                }
                world.set_feature(p, Feature::Volcano);
                volcanoes.push(p);
                if volcanoes.len() >= goal {
                    break;
                }
            }
        }
    }
    world.set_map_rng(rng);
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Board, GameState};
    #[test]
    fn continent_tables_visit_dense_then_scattered_keys_in_hks_order() {
        assert_eq!(order(vec![0, 8, 10, 13, 15, 19]), [0, 10, 19, 13, 8, 15]);
        assert_eq!(order(vec![0, 1, 2, 3, 4]), [1, 2, 3, 4, 0]);
    }
    #[test]
    fn lua_boundary_relief_inland_quota_and_map_stream() {
        // XP2 AddTerrainFromContinents over a wrapped band with isolated
        // mountain sites. Both seams are active in the two-continent cases.
        for (age, single, seed, hash, end, calls, sites) in [
            (
                3,
                true,
                17,
                1025801024,
                4097236311,
                34,
                &[145, 174, 406, 870][..],
            ),
            (
                3,
                false,
                17,
                4143831825,
                3077183694,
                649,
                &[120, 540, 696, 754, 820][..],
            ),
            (
                3,
                false,
                9,
                3728858939,
                4164570810,
                741,
                &[422, 493, 538, 551, 941][..],
            ),
            (
                3,
                false,
                37,
                3842759438,
                4179141176,
                787,
                &[174, 232, 754, 928, 938][..],
            ),
            // Island Plates uses age 1 for its old-world setting.
            (
                1,
                true,
                17,
                1025801024,
                4097236311,
                34,
                &[174, 406, 870][..],
            ),
            (
                1,
                false,
                17,
                2053818498,
                1524735589,
                684,
                &[120, 493, 667, 700][..],
            ),
        ] {
            let mut state = GameState::new(
                Board::new(40, 24, true, Terrain::Grassland),
                crate::GameSettings {
                    map_seed: seed,
                    turn_limit: 100,
                    ..Default::default()
                },
            );
            let mut context = crate::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            for i in 0..960 {
                let p = PlotId::from_index(i);
                w.set_continent(p, if single || i % 40 < 20 { 2 } else { 3 });
                if i % 29 == 0 {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            place(&mut w, &[Terrain::Grassland; 960], age);
            let b = state.board();
            let mut found = Vec::new();
            let mut sum = 0u32;
            for i in 0..960 {
                let p = PlotId::from_index(i);
                if b.feature(p) == Feature::Volcano {
                    found.push(i);
                }
                let v = if b.terrain(p) == Terrain::Mountain {
                    2
                } else {
                    u32::from(b.is_hills(p))
                };
                sum = sum.wrapping_mul(31).wrapping_add(v);
            }
            let r = state.rng().map;
            assert_eq!(
                (sum, r.seed(), r.call_count(), found.as_slice()),
                (hash, end, calls, sites)
            );
        }
    }
}
