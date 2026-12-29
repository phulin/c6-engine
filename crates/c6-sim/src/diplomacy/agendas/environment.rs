//! Both XP2 land use agendas read lifetime Stats since contact, even
//! when the observer only acquires the agenda at Nationalism.
use super::*;
use c6_rules::Terrain;

fn percentage(improved: i32, eligible: i32) -> i32 {
    if eligible == 0 {
        return 0;
    }
    // CalculateImprovedTilePercentage divides in Q8 before multiplying.
    (improved * 256 / eligible) * 100 / 256
}

pub(crate) fn improved_percentage(s: &GameState, other: PlayerId) -> i32 {
    let b = s.board();
    let mut eligible = 0;
    let mut improved = 0;
    for city in s
        .players()
        .get(other)
        .unwrap()
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
    {
        for &plot in &city.territory {
            if b.city_owner(plot) != Some(city.id)
                || b.terrain(plot) == Terrain::Mountain
                || b.natural_wonder(plot).is_some()
                || b.district(plot)
                    .and_then(|d| s.districts().get(d))
                    .is_some_and(|d| d.city == city.id)
                || city.wonder_districts.iter().any(|&(_, p)| p == plot)
            {
                continue;
            }
            eligible += 1;
            improved += i32::from(b.improvement(plot).is_some());
        }
    }
    percentage(improved, eligible)
}

fn exploitation(percent: i32, removals: i32, parks: i32) -> i32 {
    let tiles = match percent {
        0..35 => -9,
        76.. => 9,
        _ => 0,
    };
    let score = tiles + removals - 10 * parks;
    if score.abs() < 15 {
        0
    } else {
        score.signum() * Exploitation.def().amount
    }
}

fn environment(r: &CompiledRules, s: &GameState, owner: PlayerId, subject: PlayerId) -> i32 {
    // Expansion2 replaces the base effect with Kaitiakitanga. The
    // owner and unmet majors count too. Removal and CO2 ties rank
    // last, while park ties rank first. Planted forest Stats remain
    // zero because the two XP2 event gates require incompatible IDs.
    let footprint = |id| {
        s.climate()
            .account(id)
            .map_or(0, |a| a.co2(r, s.game_speed(), false))
    };
    let ours = s.diplomacy().requirements(owner, subject);
    let co2 = footprint(subject);
    let mut total_co2 = 0;
    let mut any_parks = false;
    let mut n = 0;
    let mut removal_rank = 0;
    let mut co2_rank = 0;
    let mut park_rank = 1;
    for (id, _) in s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    {
        let stats = s.diplomacy().requirements(owner, id);
        let emissions = footprint(id);
        n += 1;
        total_co2 += emissions;
        any_parks |= stats.parks_constructed > 0;
        removal_rank += i32::from(stats.feature_removals <= ours.feature_removals);
        park_rank += i32::from(stats.parks_constructed > ours.parks_constructed);
        co2_rank += i32::from(emissions <= co2);
    }
    if n <= 1 || (ours.feature_removals == 0 && !any_parks && total_co2 <= 0) {
        return 0;
    }
    let mut sum = removal_rank;
    let mut factors = 1;
    if any_parks {
        sum += park_rank;
        factors += 1;
    }
    if total_co2 > 0 {
        sum += co2_rank;
        factors += 1;
    }
    let rank = sum / factors;
    let amount = Environment.def().amount;
    if rank <= (((1.0_f32 - 60.0 * 0.01) * n as f32) as i32).max(1) {
        amount
    } else if rank as f32 >= (1.0_f32 - 40.0 * 0.01) * n as f32 {
        -amount
    } else {
        0
    }
}

pub(super) fn sample(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    kind: Opinion,
) {
    let s = w.state();
    let d = s.diplomacy();
    if !d.has_met(owner, other) || s.turn().saturating_sub(d.get(owner, other).met_turn) < 30 {
        return;
    }
    let value = match kind {
        Exploitation | Maat => {
            let stats = d.requirements(owner, other);
            exploitation(
                improved_percentage(s, other),
                stats.feature_removals,
                stats.parks_constructed,
            )
        }
        Environment => environment(r, s, owner, other),
        _ => return,
    };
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

pub(crate) fn start(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    let p = w.state().players().get(owner).unwrap();
    if !p.alive || p.kind != PlayerKind::Major {
        return;
    }
    // Ma'at excludes both random effects and shares Exploitative's
    // thresholds. Its reason is public and occupies neither random slot.
    let kind = if p.leader.and_then(c6_rules::Leader::historical_agenda)
        == Some(c6_rules::HistoricalAgenda::Maat)
    {
        Maat
    } else if p
        .random_agendas()
        .contains(&Some(RandomAgenda::Exploitative))
    {
        Exploitation
    } else if p
        .random_agendas()
        .contains(&Some(RandomAgenda::Environmentalist))
    {
        Environment
    } else {
        return;
    };
    for i in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(i);
        if other != owner
            && w.state()
                .players()
                .get(other)
                .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
        {
            sample(r, w, owner, other, kind);
        }
    }
}

#[test]
fn improved_share_truncates_twice_and_exploitation_includes_both_thresholds() {
    assert_eq!(percentage(0, 0), 0);
    assert_eq!(percentage(7, 20), 34);
    assert_eq!(percentage(19, 25), 75);
    assert_eq!(
        [34, 35, 75, 76].map(|p| exploitation(p, 6, 0)),
        [0, 0, 0, 10]
    );
    assert_eq!([14, 15, 16].map(|n| exploitation(75, n, 0)), [0, 10, 10]);
    assert_eq!([4, 5, 6].map(|n| exploitation(35, n, 2)), [-10, -10, 0]);
}
