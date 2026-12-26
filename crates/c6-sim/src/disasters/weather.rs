//! Active droughts expire before storms move. Both precede the new event
//! draw and use the climate phase in effect on entering the round.
mod placement;
use super::{damage, events::roll};
use crate::GameEvent;
use c6_core::{PlotId, Yields};
use c6_rules::{
    CompiledRules, DistrictRole,
    disasters::Source,
    weather::{DROUGHTS, STORMS, Weather},
};
use c6_state::{
    GameState, WorldMut,
    disasters::{Drought, Occurrence, Storm},
};

pub(super) fn candidates(r: &CompiledRules, s: &GameState) -> impl Iterator<Item = (Weather, u32)> {
    let intensity = s.climate().disasters.intensity;
    let warming = s.climate().temperature_change(r, s.game_speed());
    let plots = s.board().plot_count() as u32;
    STORMS
        .into_iter()
        .chain(DROUGHTS)
        .filter(move |e| e.frequency[intensity as usize] > 0)
        .map(move |e| (e, e.weight(intensity, plots, warming)))
}

pub(crate) fn drought_penalty(r: &CompiledRules, s: &GameState, p: PlotId) -> bool {
    if !s.climate().disasters.drought_at(p) {
        return false;
    }
    let b = s.board();
    let Some(city) = b.city_owner(p).and_then(|id| s.cities().get(id)) else {
        return true;
    };
    // Growth::HasDroughtPrevention requires completion, including replacements.
    // Only the improvement branch checks for pillaging.
    if city
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .any(|d| {
            d.completed
                && matches!(
                    r.district(d.kind).role,
                    DistrictRole::Dam | DistrictRole::Aqueduct
                )
        })
    {
        return false;
    }
    !city.territory.iter().any(|&q| {
        b.city_owner(q) == Some(city.id)
            && b.improvement(q)
                .is_some_and(|i| r.improvement(i).prevents_drought)
            && !b.is_improvement_pillaged(q)
            && b.geometry().distance(city.plot, q) <= crate::economy::CITY_WORK_RADIUS
    })
}

fn reassign(r: &CompiledRules, w: &mut WorldMut<'_>, plots: &[PlotId]) {
    let mut cities = Vec::new();
    for &plot in plots {
        if let Some(city) = w.state().board().city_owner(plot)
            && !cities.contains(&city)
        {
            cities.push(city);
            crate::economy::reassign_citizens(r, w, city);
        }
    }
}

pub(super) fn start(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Weather,
    events: &mut Vec<GameEvent>,
) {
    let center = placement::choose(w, event).unwrap_or(PlotId::NONE);
    let turn = w.state().turn();
    let history = w.state().climate().disasters.history.len();
    let phase = w.state().climate().phase;
    let mut record = Occurrence::new(turn, event.source, event.severity, center);
    // Only droughts use a speed-adjusted lifetime. Storms keep their
    // original number of movement steps on every speed.
    record.end_turn += if event.source == Source::Drought {
        w.state().game_speed().adjust(event.duration as i32) as u32
    } else {
        event.duration
    };
    if center == PlotId::NONE {
        // ApplyEvent records even a failed search. It does not reroll.
        w.edit_climate(|c| c.disasters.history.push(record));
        return;
    }
    if event.source == Source::Drought {
        let plots: [PlotId; 7] = placement::footprint(w.state().board(), center, 7)
            .try_into()
            .unwrap();
        w.edit_climate(|c| {
            c.disasters.droughts.push(Drought {
                history,
                active: true,
                plots,
            })
        });
        let mut impact = damage::Impact::default();
        for p in plots {
            damage::weather(r, w, p, event, 100, &mut record, &mut impact);
            lose_fertility(w, p, phase, &mut record);
        }
        impact.report(w, record.source, record.severity);
        reassign(r, w, &plots);
    } else {
        record.direction = placement::wind(w, center, true);
        let name = placement::name(r, w, center);
        // XP2 inserts the storm by value, then applies initial effects to
        // the local copy. The stored affected list starts on the first move.
        w.edit_climate(|c| {
            c.disasters.storms.push(Storm {
                history,
                active: true,
                affected: vec![],
                name,
            })
        });
        let mut affected = Vec::new();
        effects(r, w, event, &mut record, &mut affected, phase, 100);
        reassign(r, w, &affected);
    }
    w.edit_climate(|c| c.disasters.history.push(record));
    events.push(GameEvent::Disaster(record));
}

pub(super) fn resume(r: &CompiledRules, w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    let turn = w.state().turn();
    let phase = w.state().climate().phase;
    let d = &w.state().climate().disasters;
    let ended: Vec<_> = d
        .droughts
        .iter()
        .enumerate()
        .filter(|(_, x)| x.active && turn >= d.history[x.history].end_turn)
        .map(|(i, x)| (i, x.plots))
        .collect();
    let active: Vec<_> = d
        .storms
        .iter()
        .enumerate()
        .filter(|(_, x)| x.active)
        .map(|(i, x)| (i, x.history, d.history[x.history]))
        .collect();
    for (i, plots) in ended {
        w.edit_climate(|c| c.disasters.droughts[i].active = false);
        reassign(r, w, &plots);
    }
    for (i, index, mut record) in active {
        let event = STORMS
            .into_iter()
            .find(|e| e.source == record.source && e.severity == record.severity)
            .unwrap();
        let mut affected = Vec::new();
        w.edit_climate(|c| affected = std::mem::take(&mut c.disasters.storms[i].affected));
        let before = affected.len();
        let last = turn + 1 >= record.end_turn;
        let mut points = 8;
        while let Some(dir) = placement::wind(w, record.current, false) {
            let b = w.state().board();
            let next = b.geometry().neighbor(record.current, dir).unwrap();
            let cost = if event.terrain(b.terrain(next)) { 1 } else { 2 };
            // The wind draw precedes the movement cost check.
            if cost > points {
                break;
            }
            points -= cost;
            record.current = next;
            effects(
                r,
                w,
                event,
                &mut record,
                &mut affected,
                phase,
                if last { 50 } else { 100 },
            );
        }
        record.direction = placement::wind(w, record.current, true);
        reassign(r, w, &affected[before..]);
        w.edit_climate(|c| {
            c.disasters.history[index] = record;
            c.disasters.storms[i].active = !last;
            c.disasters.storms[i].affected = affected;
        });
        events.push(GameEvent::Disaster(record));
    }
}

fn effects(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Weather,
    record: &mut Occurrence,
    affected: &mut Vec<PlotId>,
    phase: u8,
    strength: u32,
) {
    let mut impact = damage::Impact::default();
    for p in placement::footprint(w.state().board(), record.current, event.hexes) {
        if affected.contains(&p) {
            continue;
        }
        affected.push(p);
        damage::weather(r, w, p, event, strength, record, &mut impact);
        if !w.state().board().is_passable_land(p) {
            continue;
        }
        if phase >= 4 {
            lose_fertility(w, p, phase, record);
            continue;
        }
        for (chance, gain) in event.gains.into_iter().zip([
            Yields::whole(1, 0, 0, 0, 0, 0),
            Yields::whole(0, 1, 0, 0, 0, 0),
        ]) {
            if chance > 0 && roll(w, 100) < chance * strength / 100 {
                w.add_fertility(p, gain);
                record.fertility_added += 1;
            }
        }
    }
    impact.report(w, record.source, record.severity);
}

fn lose_fertility(w: &mut WorldMut<'_>, p: PlotId, phase: u8, record: &mut Occurrence) {
    let chance = u32::from(phase.saturating_sub(4)) * 15;
    if chance == 0 {
        return;
    }
    let current = w.state().climate().disasters.fertility(p);
    let mut drop = |amount: i32| {
        if amount <= 0 {
            return 0;
        }
        let total = (amount as u32 / 100) * chance;
        let loss = (total / 100 + u32::from(roll(w, 100) < total % 100)) as i32;
        record.fertility_added -= loss;
        -loss
    };
    let delta = Yields::whole(
        drop(current.food),
        drop(current.production),
        drop(current.gold),
        drop(current.science),
        drop(current.culture),
        drop(current.faith),
    );
    if delta != Yields::ZERO {
        w.add_fertility(p, delta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_rules::{
        GameSpeed::{self, *},
        Terrain,
        disasters::{Intensity, Severity, accident_weight},
        stock_rules,
    };
    use c6_state::{Board, DeltaLog};

    fn field(speed: GameSpeed, limit: u32) -> GameState {
        GameState::new_at_speed(
            9,
            1,
            limit,
            Board::new(12, 10, false, Terrain::Plains),
            stock_rules().0.wonders.len(),
            speed,
        )
    }

    #[test]
    fn speed_scales_drought_expiry_and_risk_but_not_storm_duration() {
        let (r, _) = stock_rules();
        for (speed, days, minima) in [
            (Online, 2, [5, 10, 15]),
            (Quick, 3, [6, 13, 20]),
            (Standard, 5, [10, 20, 30]),
            (Epic, 7, [15, 30, 45]),
            (Marathon, 15, [30, 60, 90]),
        ] {
            let mut s = field(speed, 0);
            let mut log = DeltaLog::new();
            let mut w = s.world_mut(&mut log);
            w.set_turn(20);
            let mut messages = Vec::new();
            start(r, &mut w, DROUGHTS[0], &mut messages);
            let d = &w.state().climate().disasters;
            assert_eq!(d.history[0].end_turn, 20 + days);
            assert!(d.droughts[0].active);
            w.set_turn(19 + days);
            resume(r, &mut w, &mut messages);
            assert!(w.state().climate().disasters.droughts[0].active);
            w.set_turn(20 + days);
            resume(r, &mut w, &mut messages);
            assert!(!w.state().climate().disasters.droughts[0].active);
            start(r, &mut w, STORMS[0], &mut messages);
            let record = w.state().climate().disasters.history[1];
            assert_eq!(record.end_turn, record.turn + 3);
            for (severity, threshold) in [Severity::Minor, Severity::Major, Severity::Extreme]
                .into_iter()
                .zip(minima)
            {
                assert_eq!(
                    accident_weight(Intensity::Moderate, severity, threshold - 1, speed),
                    None
                );
                assert_eq!(
                    accident_weight(Intensity::Moderate, severity, threshold, speed),
                    Some(0)
                );
                assert_eq!(
                    accident_weight(Intensity::Minimal, severity, threshold + 1, speed),
                    Some(threshold + 2)
                );
            }
        }
    }
}
