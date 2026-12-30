//! City::Religion's saved estimate is refreshed after SpreadMyReligion.
//! It can survive a change to routes or pressure without a follower change.
use super::{pressure::*, *};
use crate::state::{City, NextReligion};

pub(crate) fn invalidate_nearby(w: &mut WorldMut<'_>, plot: c6_core::PlotId) {
    let s = w.state();
    let pending: Vec<_> = s
        .cities()
        .iter()
        .filter_map(|(id, c)| {
            (c.next_religion != NextReligion::Pending
                && s.board().geometry().distance(plot, c.plot) < 2 * PASSIVE_PRESSURE_RADIUS
                && s.players().get(c.owner)?.alive)
                .then_some(id)
        })
        .collect();
    for id in pending {
        w.edit_city(id, |c| c.next_religion = NextReligion::Pending);
    }
}

fn estimate(city: &City, rates: &[i64]) -> NextReligion {
    let total = rates.iter().sum::<i64>();
    let Some(index) = rates.iter().position(|&rate| rate > total / 2) else {
        return NextReligion::None;
    };
    let religion = ReligionId::from_index(index);
    if city.majority_religion() == Some(religion) {
        return NextReligion::None;
    }
    // Secular pressure counts toward the lifetime denominator. XP2 adds
    // one even at exact divisibility, after halving both Q8 totals.
    let lifetime = city
        .faiths
        .iter()
        .map(|f| i64::from(f.pressure_q8))
        .sum::<i64>();
    let needed = lifetime / 2 - i64::from(city.pressure_q8(religion));
    let turns = (needed / (rates[index] - total / 2)) as i32 + 1;
    NextReligion::Conversion { religion, turns }
}

pub(crate) fn update_forecasts(w: &mut WorldMut<'_>) {
    let rules = w.rules();
    let s = w.state();
    let targets: Vec<_> = s
        .cities()
        .iter()
        .filter_map(|(_, c)| {
            (c.next_religion == NextReligion::Pending && s.players().get(c.owner)?.alive)
                .then_some(c)
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let count = s.religions().slot_count();
    let mut totals = vec![0_i64; count * targets.len()];
    let mut routes = Vec::new();
    for (from, source) in s.cities().iter() {
        let Some(faith) = source.majority_religion() else {
            continue;
        };
        let Some(rel) = s.religions().get(faith) else {
            continue;
        };
        // GetTotalPressureOnCity calls the source player's query directly.
        // The panel's separate per-source alliance multiplier does not apply.
        let range = radius(rules, s, source.owner);
        let base = local_pressure(rules, s, source, rel.holy_city);
        routes.clear();
        route_pressure(rules, s, from, |dest, outgoing, modifier| {
            routes.push((dest, outgoing, modifier))
        });
        for (i, target) in targets.iter().enumerate() {
            if from == target.id {
                continue;
            }
            let mut trade = TradePressure::default();
            for &(dest, outgoing, modifier) in &routes {
                if dest == target.id {
                    trade.include(outgoing, modifier);
                }
            }
            let mut rate = trade.total();
            if s.board().geometry().distance(source.plot, target.plot) <= range {
                rate += base;
            }
            if rate > 0 && !blocked(s, target, faith, rel.founder) {
                totals[i * count + faith.index()] += i64::from(rate);
            }
        }
    }
    let updates: Vec<_> = targets
        .into_iter()
        .enumerate()
        .map(|(i, c)| (c.id, estimate(c, &totals[i * count..(i + 1) * count])))
        .collect();
    for (id, next) in updates {
        w.edit_city(id, |c| c.next_religion = next);
    }
}
