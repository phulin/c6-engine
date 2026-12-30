//! Active droughts expire before storms move. Both precede the new event
//! draw and use the climate phase in effect on entering the round.
mod placement;
use super::{damage, events::roll};
use crate::GameEvent;
use crate::WorldMut;
use crate::state::{
    GameState,
    disasters::{Drought, Occurrence, Storm},
};
use c6_core::{PlotId, Yields};
use c6_rules::{
    CompiledRules, DistrictRole,
    disasters::Source,
    weather::{DROUGHTS, STORMS, Weather},
};
pub(crate) use placement::footprint;
#[cfg(test)]
pub(crate) use placement::wind_options;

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

pub(super) fn start(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Weather,
    events: &mut Vec<GameEvent>,
) {
    let center = placement::choose(w, event).unwrap_or(PlotId::NONE);
    start_at(r, w, event, center, events);
}

pub(crate) fn start_at(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Weather,
    center: PlotId,
    events: &mut Vec<GameEvent>,
) {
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
        // ComputeDroughtPlots takes the complete inner neighborhood in
        // IterateNeighbors order. ApplyDroughtEffects consumes rolls in
        // that order, unlike a seven-hex storm's clockwise footprint.
        let plots = {
            let mut area = w.state().board().geometry().neighborhood(center, 1);
            std::array::from_fn(|_| area.next().expect("drought requires a complete inner ring"))
        };
        let location = w.state().disaster_location(center);
        w.edit_climate(|c| {
            c.disasters.locations.push((history, location));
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
        impact.report(w, &mut record);
        notice(w.state(), events, history, record, &plots);
    } else {
        record.direction = placement::wind(w, center, true);
        let name = placement::name(r, w, center);
        // XP2 inserts the storm by value, then applies initial effects to
        // the local copy. The stored affected list starts on the first move.
        w.edit_climate(|c| {
            c.disasters.storms.push(Storm {
                history,
                active: true,
                turn_end_plots: vec![center],
                affected: vec![],
                name,
            })
        });
        let mut affected = Vec::new();
        effects(r, w, event, &mut record, &mut affected, phase, 100);
        notice(
            w.state(),
            events,
            history,
            record,
            &footprint(w.state().board(), center, event.hexes),
        );
    }
    w.edit_climate(|c| c.disasters.history.push(record));
    events.push(GameEvent::Disaster(record));
}

pub(crate) fn resume(r: &CompiledRules, w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    resume_with_wind(r, w, events, placement::wind);
}

pub(crate) fn resume_with_wind(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
    mut wind: impl FnMut(&mut WorldMut<'_>, PlotId, bool) -> Option<c6_core::Direction>,
) {
    let turn = w.state().turn();
    let phase = w.state().climate().phase;
    let d = &w.state().climate().disasters;
    let ended: Vec<_> = d
        .droughts
        .iter()
        .enumerate()
        .filter(|(_, x)| x.active && turn >= d.history[x.history].end_turn)
        .map(|(i, _)| i)
        .collect();
    let active: Vec<_> = d
        .storms
        .iter()
        .enumerate()
        .filter(|(_, x)| x.active)
        .map(|(i, x)| (i, x.history, d.history[x.history]))
        .collect();
    for i in ended {
        w.edit_climate(|c| c.disasters.droughts[i].active = false);
    }
    for (i, index, mut record) in active {
        let event = STORMS
            .into_iter()
            .find(|e| e.source == record.source && e.severity == record.severity)
            .unwrap();
        let mut affected = Vec::new();
        w.edit_climate(|c| affected = std::mem::take(&mut c.disasters.storms[i].affected));
        let last = turn + 1 >= record.end_turn;
        let mut points = 8;
        let mut steps = Vec::with_capacity(points);
        while let Some(dir) = wind(w, record.current, false) {
            let b = w.state().board();
            let next = b.geometry().neighbor(record.current, dir).unwrap();
            let cost = if event.terrain(b.terrain(next)) { 1 } else { 2 };
            // The wind draw precedes the movement cost check.
            if cost > points {
                break;
            }
            points -= cost;
            steps.push(next);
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
        record.direction = wind(w, record.current, true);
        // MoveActiveStorms sends a fresh tally at the endpoint, before
        // adding the turn's effects to history and retiring the storm.
        let old = w.state().climate().disasters.history[index];
        let mut today = record;
        today.tiles_damaged -= old.tiles_damaged;
        today.population_lost -= old.population_lost;
        today.units_lost -= old.units_lost;
        today.fertility_added -= old.fertility_added;
        if last {
            today.direction = None;
        }
        notice(
            w.state(),
            events,
            index,
            today,
            &footprint(w.state().board(), record.current, event.hexes),
        );
        w.edit_climate(|c| {
            c.disasters.history[index] = record;
            c.disasters.storms[i].turn_end_plots.push(record.current);
            c.disasters.storms[i].active = !last;
            c.disasters.storms[i].affected = affected;
        });
        events.push(GameEvent::Disaster(record));
        events.push(GameEvent::StormMoved {
            storm: i,
            steps,
            endpoint: record.current,
        });
    }
}

// IsStormRevealed and IsDroughtRevealed test any revealed plot in
// the current footprint. Neither requires live visibility of the center.
fn notice(
    s: &GameState,
    events: &mut Vec<GameEvent>,
    history: usize,
    event: Occurrence,
    plots: &[PlotId],
) {
    for (recipient, p) in s.players().iter() {
        if p.alive
            && p.kind == crate::state::PlayerKind::Major
            && plots.iter().any(|q| p.discovered.contains(q.index()))
        {
            events.push(GameEvent::WeatherNotice {
                recipient,
                history,
                event,
            });
        }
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
    impact.report(w, record);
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
    use crate::state::Board;
    use c6_rules::{
        GameSpeed::{self, *},
        Terrain,
        disasters::{Intensity, Severity, accident_weight},
        stock_rules,
    };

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
            let mut context = crate::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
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
