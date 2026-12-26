//! Start-bias lotteries operate on the remaining plots for each seat.
//! Removing a plot can force a chain of other seats to a single choice.
use super::{Board, Feature, PlotId, Terrain, around};
use c6_core::StockRng;
use c6_rules::starts::{Preference, Start};

fn reserve(pool: &mut [Vec<PlotId>], owner: usize, p: PlotId) {
    for i in 0..pool.len() {
        if i == owner {
            continue;
        }
        if let Some(k) = pool[i].iter().rposition(|&q| q == p) {
            pool[i].remove(k);
            if pool[i].len() == 1 {
                reserve(pool, i, pool[i][0]);
            }
        }
    }
}

fn liked(
    b: &Board,
    bases: &[Terrain],
    options: &[PlotId],
    rows: &[Preference],
    minor: bool,
) -> Vec<PlotId> {
    use Preference::*;
    let matches = |q| {
        rows.iter().any(|row| match *row {
            Resource(k) => b.resource(q) == Some(k),
            Vegetation(f) => b.feature(q) == f,
            Floodplain(t) => b.feature(q) == Feature::Floodplains && b.terrain(q) == t,
            Flat(t) => b.terrain(q) == t && !b.is_hills(q),
            Hill(t) => b.terrain(q) == t && b.is_hills(q),
            Mountain(t) => b.terrain(q) == Terrain::Mountain && bases[q.index()] == t,
            River => b.has_any_river(q),
        })
    };
    let radius = if minor { 2 } else { 3 };
    let find = |r, end| {
        options
            .iter()
            .copied()
            .filter(|&p| around(b, p, r, end).any(matches))
            .collect::<Vec<_>>()
    };
    match rows[0] {
        Resource(_) => find(radius - 1, radius - 1),
        River => {
            let out = find(1, 0);
            if out.is_empty() && !minor {
                find(3, 2)
            } else {
                out
            }
        }
        _ => {
            let terrain = matches!(rows[0], Flat(_) | Hill(_) | Mountain(_));
            let mut values = Vec::new();
            for &p in options {
                let adjacent = around(b, p, radius, radius - 1)
                    .filter(|&q| q != p && matches(q))
                    .count();
                // A center feature helps qualify but does not score. A
                // center terrain counts only in the score.
                if adjacent > 0 || (!terrain && matches(p)) {
                    values.push((p, adjacent + usize::from(terrain && matches(p))));
                }
            }
            values.sort_by_key(|v| std::cmp::Reverse(v.1));
            values.into_iter().map(|v| v.0).collect()
        }
    }
}

pub(super) fn assign(
    b: &Board,
    bases: &[Terrain],
    starts: &[PlotId],
    seats: &[Start],
    minor: bool,
    rng: &mut StockRng,
) -> Vec<PlotId> {
    use Preference::*;
    let mut pool = vec![starts.to_vec(); seats.len()];
    for tier in 1..=5 {
        let mut draw = Vec::new();
        for (i, seat) in seats.iter().enumerate() {
            draw.extend(seat.rows.iter().filter(|r| r.0 == tier).map(|_| i));
        }
        rng.shuffle_table(&mut draw);
        for &i in &draw {
            let mut groups: [Vec<_>; 4] = Default::default();
            for &(t, row) in &seats[i].rows {
                if t != tier {
                    continue;
                }
                let k = match row {
                    Resource(_) => 0,
                    Flat(_) | Hill(_) | Mountain(_) => 2,
                    River => 3,
                    _ => 1,
                };
                groups[k].push(row);
            }
            for group in &groups {
                if group.is_empty() {
                    continue;
                }
                let selected = liked(b, bases, &pool[i], group, minor);
                if !selected.is_empty() {
                    pool[i] = selected;
                    if pool[i].len() == 1 {
                        let plot = pool[i][0];
                        reserve(&mut pool, i, plot);
                    }
                }
            }
        }
        if tier < 5 {
            for i in draw {
                if pool[i].len() > 1 {
                    let p = pool[i][0];
                    reserve(&mut pool, i, p);
                }
            }
        } else {
            // The last tier reserves every surviving choice for this
            // player before restoring unheld starts to the empty seats.
            for i in 0..pool.len() {
                if pool[i].len() > 1 {
                    for p in pool[i].clone() {
                        if pool[i].contains(&p) {
                            reserve(&mut pool, i, p);
                        }
                    }
                }
            }
        }
    }
    let mut spare = starts.to_vec();
    for choices in &pool {
        for p in choices {
            if let Some(slot) = spare.iter().position(|q| q == p) {
                spare.remove(slot);
                break;
            }
        }
    }
    let mut spare = spare.into_iter();
    pool.iter()
        .map(|v| {
            v.first()
                .copied()
                .or_else(|| spare.next())
                .unwrap_or(PlotId::NONE)
        })
        .collect()
}
