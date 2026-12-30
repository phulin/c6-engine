//! XP2 district and capital agendas. The two Babylon effects read the
//! board at turn start. City Planner retains its last event sample.
use super::*;
use crate::lifecycle::score::city_specialties;
use c6_rules::Leader;

fn threshold(done: usize, possible: usize) -> Option<AgendaLead> {
    if possible < 3 {
        return None;
    }
    match done * 100 / possible {
        81.. => Some(High),
        0..60 => Some(Low),
        _ => None,
    }
}

fn planner(r: &CompiledRules, s: &GameState, id: PlayerId) -> Option<AgendaLead> {
    let p = s.players().get(id)?;
    let mut done = 0;
    let mut possible = 0;
    for city in p.cities.iter().filter_map(|&id| s.cities().get(id)) {
        done += city_specialties(r, s, p, city) as usize;
        possible += economy::district_capacity(r, s, city).limit;
    }
    threshold(done, possible)
}

/// OnCityDestroyed runs before erasure. District removal, building
/// completion and gains of extra capacity alone do not invalidate.
pub(crate) fn changed(w: &mut WorldMut<'_>, other: PlayerId) {
    let r = w.rules();
    if !w
        .state()
        .players()
        .get(other)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return;
    }
    let mut result = None;
    for i in 0..w.state().players().slot_count() {
        let owner = PlayerId::from_index(i);
        if other == owner {
            continue;
        }
        let s = w.state();
        let Some(kinds) = s
            .players()
            .get(owner)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
            .and_then(|p| p.leader)
            .and_then(Leader::district_threshold)
        else {
            continue;
        };
        let sample = *result.get_or_insert_with(|| planner(r, s, other));
        let mut req = s.diplomacy().requirements(owner, other);
        if req.district_lead == sample {
            continue;
        }
        req.district_lead = sample;
        w.set_requirements(owner, other, req);
        if req.district_contact_mature {
            apply(w, owner, other, kinds, sample);
        }
    }
}

fn spread_score(cities: i32, full: i32, counts: impl Iterator<Item = i32>) -> i32 {
    let mut frequent = 0;
    let mut rare = 0;
    for n in counts.filter(|&n| n > 0) {
        frequent += i32::from(4 * n >= 3 * cities);
        rare += i32::from(2 * n < cities);
    }
    let diversity = if frequent == 0 {
        2 * rare
    } else {
        -8 * frequent
    };
    (5 * full - 2 * (cities - full) + diversity).clamp(-15, 15)
}

fn spread(r: &CompiledRules, s: &GameState, other: PlayerId) -> i32 {
    let p = s.players().get(other).unwrap();
    let mut full = 0;
    let mut counts = vec![0; r.districts.len() + 1];
    for city in p.cities.iter().filter_map(|&id| s.cities().get(id)) {
        // Internal Wonder districts complete at placement, even while the building is unfinished.
        counts[r.districts.len()] += city.wonder_districts.len() as i32;
        let mut done = 0;
        for d in city
            .districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .filter(|d| d.completed)
        {
            done += usize::from(r.district(d.kind).specialty);
            counts[d.kind.index()] += 1;
        }
        full += i32::from(done + 1 >= economy::district_capacity(r, s, city).limit);
    }
    spread_score(p.cities.len() as i32, full, counts.into_iter())
}

/// PlayerTurnStarted tests true on attachment, then invalidates only
/// on owner starts. Attaching Turtler must leave District Spread alone.
pub(super) fn capitals(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let has_city = !s.players().get(owner).unwrap().cities.is_empty();
    let captured = s
        .players()
        .get(other)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .any(|c| c.is_original_capital && c.original_owner != other);
    apply(
        w,
        owner,
        other,
        [TurtlerPeaceful, TurtlerConquest],
        has_city.then_some(if captured { Low } else { High }),
    );
}

pub(crate) fn start(w: &mut WorldMut<'_>, owner: PlayerId) {
    let r = w.rules();
    let Some(p) = w
        .state()
        .players()
        .get(owner)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return;
    };
    let spread_kind = p.leader.and_then(Leader::district_spread);
    let planner_kinds = p.leader.and_then(Leader::district_threshold);
    let turtler = p.random_agendas().contains(&Some(RandomAgenda::Turtler));
    if !turtler && planner_kinds.is_none() && spread_kind.is_none() {
        return;
    }
    for index in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(index);
        let s = w.state();
        let d = s.diplomacy();
        if owner == other
            || !d.has_met(owner, other)
            || s.turn().saturating_sub(d.get(owner, other).met_turn) < 30
        {
            continue;
        }
        let Some(_) = s
            .players()
            .get(other)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
        else {
            continue;
        };
        if turtler {
            capitals(w, owner, other);
        }
        if let Some(kind) = spread_kind {
            let value = spread(r, w.state(), other);
            w.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    value,
                    active: value != 0,
                    recovery_turns: 0,
                },
            );
        }
        if let Some(kinds) = planner_kinds {
            let mut req = w.state().diplomacy().requirements(owner, other);
            if !req.district_contact_mature {
                req.district_contact_mature = true;
                w.set_requirements(owner, other, req);
                apply(w, owner, other, kinds, req.district_lead);
            }
        }
    }
}

#[test]
fn planner_truncates_before_strict_thresholds_and_spread_counts_exact_types() {
    assert_eq!(threshold(2, 2), None);
    assert_eq!(threshold(0, 3), Some(Low));
    assert_eq!(threshold(3, 5), None);
    assert_eq!(threshold(17, 21), None);
    assert_eq!(threshold(18, 21), Some(High));
    assert_eq!(spread_score(4, 3, [4, 3, 1].into_iter()), -3);
    assert_eq!(spread_score(4, 2, [2, 1, 0].into_iter()), 8);
    assert_eq!(spread_score(4, 0, [4, 3].into_iter()), -15);
}
