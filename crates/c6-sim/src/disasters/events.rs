//! Gathering Storm makes one weighted draw for all eligible sites each round.
use super::{accidents, damage};
use crate::GameEvent;
use c6_core::EntityId;
use c6_core::{PlotId, Yields};
use c6_rules::{
    CompiledRules, DistrictRole, Feature, ResourceClass, Terrain,
    disasters::{EVENTS, Event, FLOOD_YIELDS, Source},
};
use c6_state::{GameState, WorldMut, disasters::Occurrence};

pub(super) fn roll(w: &mut WorldMut<'_>, limit: u32) -> u32 {
    // XP2 takes a 16-bit range and consumes a draw even on 0 or 1.
    w.gameplay_rng().below(limit)
}

fn expected_turns(state: &GameState) -> u32 {
    state
        .end_turn()
        .map(|end| end.saturating_sub(u64::from(state.start_turn())) as u32)
        .filter(|&duration| duration > 0)
        .unwrap_or_else(|| state.game_speed().turn_limit())
}

fn activity(w: &mut WorldMut<'_>, turns: u32, events: &mut Vec<GameEvent>) {
    let s = w.state();
    let sites = &s.climate().disasters;
    let mut named = 0u32;
    let mut active = 0u32;
    let mut normal = 0u32;
    for v in &sites.volcanoes {
        if s.board().natural_wonder(v.plot).is_none() {
            normal += 1;
            named += u32::from(v.named);
            active += u32::from(v.active_since.is_some());
        }
    }
    if named == 0 {
        return;
    }
    let total = sites.volcanoes.len() as u32;
    let percent = (active + total - normal) * 100 / total;
    let target = sites.intensity.active_percent();
    let activate = percent < target;
    let mut interval = turns / (normal * 2);
    let count = if activate {
        interval /= ((target - percent) * named / 100).max(1);
        named - active
    } else {
        active
    };
    if count == 0 || roll(w, interval) != 0 {
        return;
    }
    let index = roll(w, count) as usize;
    let s = w.state();
    let chosen = s
        .climate()
        .disasters
        .volcanoes
        .iter()
        .enumerate()
        .filter(|(_, v)| {
            s.board().natural_wonder(v.plot).is_none()
                && v.named
                && v.active_since.is_none() == activate
        })
        .nth(index)
        .unwrap()
        .0;
    let plot = s.climate().disasters.volcanoes[chosen].plot;
    let turn = s.turn();
    w.edit_climate(|c| c.disasters.volcanoes[chosen].active_since = activate.then_some(turn));
    super::reports::activity(w.state(), events, plot, activate);
}

#[derive(Clone, Copy)]
struct Candidate {
    event: Event,
    site: usize,
    weight: u32,
    warming: u32,
}

pub(super) fn floodplains<'a>(
    s: &'a GameState,
    river: &'a c6_state::disasters::River,
) -> impl Iterator<Item = PlotId> + 'a {
    river.banks.iter().copied().filter(move |&p| {
        s.board()
            .floodplain_rivers(p)
            .iter()
            .any(|f| f.river == river.id)
    })
}

fn candidates(r: &CompiledRules, s: &GameState) -> Vec<Candidate> {
    let sites = &s.climate().disasters;
    let temp = s.climate().temperature_change(r, s.game_speed());
    let mut result = Vec::new();
    for event in EVENTS {
        let mut add = |site, counts: [u32; 3]| {
            let first = counts[event.severity.index()] == 0;
            let weight = event.weight(sites.intensity, first, temp);
            if weight > 0 {
                result.push(Candidate {
                    event,
                    site,
                    weight,
                    warming: weight.saturating_sub(event.weight(sites.intensity, first, 0.0)),
                });
            }
        };
        if event.source == Source::River {
            for (i, river) in sites.rivers.iter().enumerate() {
                if river.named && floodplains(s, river).next().is_some() {
                    add(i, river.floods);
                }
            }
        } else {
            for (i, v) in sites.volcanoes.iter().enumerate() {
                let source = match s.board().natural_wonder(v.plot) {
                    Some(k) => r.natural_wonders[k.index()].eruption,
                    None => (v.named && v.active_since.is_some()).then_some(Source::Volcano),
                };
                if Some(event.source) == source {
                    add(i, v.eruptions);
                }
            }
        }
    }
    result
}

fn hazard_chances(
    s: &GameState,
    choices: &[Candidate],
    weather: &[(c6_rules::weather::Weather, u32)],
    one_off: &[(Source, u32)],
    total: u32,
) -> c6_state::climate::HazardChances {
    // All events share a denominator, including reactors, fires, meteors and
    // the no-event weight. Truncate only after summing each category.
    let percent = |weight: u32| (weight * 100 / total.max(1)) as u8;
    let (mut eruption, mut flood, mut flood_extra) = (0, 0, 0);
    for choice in choices {
        if choice.event.source == Source::River {
            flood += choice.weight;
            flood_extra += choice.warming;
        } else {
            eruption += choice.weight;
        }
    }
    let intensity = s.climate().disasters.intensity;
    let plots = s.board().plot_count() as u32;
    let (mut storm, mut storm_extra, mut drought, mut drought_extra) = (0, 0, 0, 0);
    for &(event, weight) in weather {
        let extra = weight.saturating_sub(event.weight(intensity, plots, 0.0));
        if event.source == Source::Drought {
            drought += weight;
            drought_extra += extra;
        } else {
            storm += weight;
            storm_extra += extra;
        }
    }
    let (mut fire, mut fire_extra, mut other) = (0, 0, 0);
    for &(source, weight) in one_off {
        if matches!(source, Source::RainforestFire | Source::ForestFire) {
            fire += weight;
            fire_extra += weight.saturating_sub(source.one_off_weight(intensity, plots, 0.0));
        } else {
            other += weight;
        }
    }
    c6_state::climate::HazardChances {
        fire: percent(fire),
        fire_from_warming: percent(fire_extra),
        one_off: percent(other),
        eruption: percent(eruption),
        flood: percent(flood),
        storm: percent(storm),
        drought: percent(drought),
        flood_from_warming: percent(flood_extra),
        storm_from_warming: percent(storm_extra),
        drought_from_warming: percent(drought_extra),
    }
}

pub(crate) fn advance(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    forced: bool,
    events: &mut Vec<GameEvent>,
) {
    super::weather::resume(r, w, events);
    let mut notices = super::reports::Notices::default();
    super::one_off::resume_with_notices(r, w, events, &mut notices);
    let from = events.len();
    draw(r, w, forced, events);
    notices.collect(w.state(), &events[from..]);
    notices.send(w.state(), events);
}

fn draw(r: &CompiledRules, w: &mut WorldMut<'_>, forced: bool, events: &mut Vec<GameEvent>) {
    let turns = expected_turns(w.state());
    activity(w, turns, events);
    let choices = candidates(r, w.state());
    let weather: Vec<_> = super::weather::candidates(r, w.state()).collect();
    let accidents = accidents::candidates(w.state());
    let one_off = super::one_off::candidates(r, w.state());
    let weight = choices.iter().map(|x| x.weight).sum::<u32>()
        + weather.iter().map(|x| x.1).sum::<u32>()
        + accidents.iter().map(|x| x.weight).sum::<u32>()
        + one_off.iter().map(|x| x.1).sum::<u32>();
    let total = weight.max(turns.saturating_mul(10));
    let chances = hazard_chances(w.state(), &choices, &weather, &one_off, total);
    if chances != w.state().climate().hazard_chances {
        w.edit_climate(|c| c.hazard_chances = chances);
    }
    if forced {
        // Only the draw is replaced. The climate screen keeps the ordinary odds.
        roll(w, 1);
        return;
    }
    let mut ticket = roll(w, total);
    for choice in choices {
        if ticket < choice.weight {
            let result = resolve_at(r, w, choice.event, choice.site, events);
            events.push(GameEvent::Disaster(result));
            return;
        }
        ticket -= choice.weight;
    }
    // XP2 registration order places nuclear risks between storms and droughts.
    let mut weather = weather.into_iter().peekable();
    while let Some((event, weight)) = weather.next_if(|(e, _)| e.source != Source::Drought) {
        if ticket < weight {
            super::weather::start(r, w, event, events);
            return;
        }
        ticket -= weight;
    }
    for accident in accidents {
        if ticket < accident.weight {
            events.push(GameEvent::Disaster(accidents::trigger(r, w, accident)));
            return;
        }
        ticket -= accident.weight;
    }
    for (event, weight) in weather {
        if ticket < weight {
            super::weather::start(r, w, event, events);
            return;
        }
        ticket -= weight;
    }
    for (source, weight) in one_off {
        if ticket < weight {
            super::one_off::start(r, w, source, events);
            return;
        }
        ticket -= weight;
    }
    // All remaining weight belongs to the final no-event entry.
}

// The river manager checks dams first, then the flood prevention wonder.
fn protector(r: &CompiledRules, s: &GameState, plots: &[PlotId]) -> Option<PlotId> {
    let b = s.board();
    plots
        .iter()
        .copied()
        .find(|&p| {
            b.district(p)
                .and_then(|id| s.districts().get(id))
                .is_some_and(|d| {
                    d.completed && !d.pillaged && r.district(d.kind).role == DistrictRole::Dam
                })
        })
        .or_else(|| {
            plots.iter().copied().find(|&p| {
                b.wonder(p)
                    .is_some_and(|k| r.wonders[k.index()].prevents_floods && !b.wonder_pillaged(k))
            })
        })
}

#[cfg(test)]
fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, choice: Candidate) -> Occurrence {
    apply_at(r, w, choice.event, choice.site)
}

pub(super) fn other_rims(b: &c6_state::Board, p: PlotId) -> impl Iterator<Item = PlotId> + '_ {
    b.natural_wonder(p).into_iter().flat_map(move |k| {
        b.geometry()
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter(move |&q| b.natural_wonder(q) == Some(k))
    })
}

fn eruption_plots(b: &c6_state::Board, p: PlotId) -> (Vec<PlotId>, usize) {
    let ring = |center| {
        b.geometry()
            .neighbors_raw(center)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter(|&n| {
                b.natural_wonder(n).is_none()
                    && (b.is_navigable_water(n) || b.is_passable_land(n))
                    && matches!(
                        b.feature(n),
                        Feature::None
                            | Feature::Woods
                            | Feature::Rainforest
                            | Feature::Marsh
                            | Feature::VolcanicSoil
                            | Feature::Lake
                    )
            })
    };
    let mut plots: Vec<_> = ring(p).collect();
    let split = plots.len();
    for q in other_rims(b, p) {
        // Both rims affect shared neighbors independently.
        plots.extend(ring(q));
    }
    (plots, split)
}

#[cfg(test)]
pub(crate) fn apply_at(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Event,
    site: usize,
) -> Occurrence {
    resolve_at(r, w, event, site, &mut Vec::new())
}

pub(crate) fn resolve_at(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Event,
    site: usize,
    events: &mut Vec<GameEvent>,
) -> Occurrence {
    let s = w.state();
    let sites = &s.climate().disasters;
    let b = s.board();
    let river = (event.source == Source::River).then(|| sites.rivers[site].id);
    let (plot, targets, split) = if river.is_some() {
        let plots: Vec<_> = floodplains(s, &sites.rivers[site]).collect();
        (plots[0], plots, 0)
    } else {
        let p = sites.volcanoes[site].plot;
        let (plots, split) = eruption_plots(b, p);
        (p, plots, split)
    };
    let mut record = Occurrence::new(s.turn(), event.source, event.severity, plot);
    record.river = river;
    let prevention = river.and_then(|_| protector(r, s, &targets));
    record.mitigated = prevention.is_some();
    w.edit_climate(|climate| {
        let d = &mut climate.disasters;
        let counts = if river.is_some() {
            &mut d.rivers[site].floods
        } else {
            &mut d.volcanoes[site].eruptions
        };
        counts[event.severity.index()] += 1;
    });
    let mut impact = damage::Impact::default();
    if !record.mitigated {
        if river.is_none() {
            for &p in &targets {
                if w.state()
                    .board()
                    .resource(p)
                    .is_some_and(|k| r.resource(k).class == ResourceClass::Bonus)
                {
                    w.set_resource(p, c6_core::ResourceKind::NONE);
                    // The resource disappears before the improvement row,
                    // including on governor-protected plots.
                    if w.state().board().owner(p).is_some() {
                        crate::economy::reconcile_resource_changes(r, w);
                    }
                }
            }
        }
        if river.is_some() {
            // Avoidance suppresses every damage draw on these banks, but
            // never removes a plot from the subsequent fertility pass.
            let mut exposed = Vec::with_capacity(targets.len());
            let mut notified = false;
            for &bank in &targets {
                let s = w.state();
                if let Some(owner) = s.board().owner(bank).and_then(|id| s.players().get(id))
                    && owner.alive
                    && owner.kind == c6_state::PlayerKind::Major
                    && r.leader(owner.leader).is_some_and(|l| l.avoids_floods)
                {
                    if !notified {
                        super::reports::avoidance(s, events, bank, owner.id, event.severity);
                        notified = true;
                    }
                } else {
                    exposed.push(bank);
                }
            }
            damage::resolve(r, w, event, &exposed, &mut record, &mut impact);
        } else {
            for ring in [&targets[..split], &targets[split..]] {
                if !ring.is_empty() {
                    damage::resolve(r, w, event, ring, &mut record, &mut impact);
                }
            }
        }
    }
    // The river and volcano managers signal casualties before adding yields.
    // Damage can already have forced a reassignment through ChangePopulation.
    impact.report(w, &mut record);
    record.fertility_added = if river.is_some() {
        flood_yields(w, event, &targets, record.mitigated) as i32
    } else {
        (eruption_yields(w, event, &targets[..split])
            + eruption_yields(w, event, &targets[split..])) as i32
    };
    if river.is_some() {
        super::reports::flood(w.state(), events, record, &targets, prevention);
    } else {
        super::reports::eruption(w.state(), events, record);
    }
    if let Some(owner) = prevention.and_then(|p| w.state().board().owner(p)) {
        crate::progression::ages::record_with_rules(
            r,
            w,
            owner,
            crate::progression::ages::Moment::First(c6_state::MomentKey::RiverFloodPrevented),
        );
    }
    w.edit_climate(|climate| climate.disasters.history.push(record));
    record
}

const GAINS: [Yields; 4] = [
    Yields::whole(1, 0, 0, 0, 0, 0),
    Yields::whole(0, 1, 0, 0, 0, 0),
    Yields::whole(0, 0, 0, 1, 0, 0),
    Yields::whole(0, 0, 0, 0, 1, 0),
];

fn flood_yields(w: &mut WorldMut<'_>, event: Event, plots: &[PlotId], protected: bool) -> u32 {
    if w.state().climate().halts_fertility() {
        return 0;
    }
    let mut added = 0;
    for (terrain, rows) in [Terrain::Desert, Terrain::Grassland, Terrain::Plains]
        .into_iter()
        .zip(FLOOD_YIELDS[event.severity.index()])
    {
        for (chance, gain) in rows.into_iter().zip(GAINS) {
            if chance == 0 {
                continue;
            }
            let chance = if protected { chance / 2 } else { chance };
            for &p in plots {
                // XP2 rolls each row before checking the matching floodplain.
                if roll(w, 100) < chance
                    && w.state().board().feature(p) == Feature::Floodplains
                    && w.state().board().terrain(p) == terrain
                {
                    w.add_fertility(p, gain);
                    added += 1;
                }
            }
        }
    }
    added
}

fn eruption_yields(w: &mut WorldMut<'_>, event: Event, plots: &[PlotId]) -> u32 {
    let mut added = 0;
    for (chance, gain) in event.fertility.into_iter().zip(GAINS) {
        if chance == 0 {
            continue;
        }
        for &p in plots {
            if w.state().board().is_passable_land(p) && roll(w, 100) < chance {
                if w.state().board().feature(p) != Feature::VolcanicSoil {
                    w.set_feature(p, Feature::VolcanicSoil);
                }
                w.add_fertility(p, gain);
                added += 1;
            }
        }
    }
    added
}

#[test]
fn disaster_expected_turns_use_explicit_limit_then_speed_calendar() {
    use c6_rules::GameSpeed::*;
    for (speed, turns) in [
        (Online, 250),
        (Quick, 330),
        (Standard, 500),
        (Epic, 750),
        (Marathon, 1500),
    ] {
        for (limit, total) in [(0, turns), (135, 135)] {
            let state = GameState::new_at_speed(
                1,
                2,
                limit,
                c6_state::Board::new(8, 8, true, Terrain::Plains),
                0,
                speed,
            );
            assert_eq!(expected_turns(&state), total);
        }
    }
}

#[test]
fn disaster_expected_turns_count_only_rounds_after_the_opening() {
    use c6_rules::{Era, GameSpeed};
    for (limit, custom) in [(500, false), (150, true), (0, false), (10, false)] {
        let s = GameState::new_at_era(
            1,
            2,
            limit,
            c6_state::Board::new(8, 8, true, Terrain::Plains),
            0,
            GameSpeed::Standard,
            Era::Industrial,
            custom,
        );
        assert!(s.start_turn() > 11);
        assert_eq!(
            expected_turns(&s),
            match limit {
                500 => 501 - s.start_turn(),
                150 => 150,
                _ => 500,
            }
        );
    }
}

#[cfg(test)]
mod gotm_218;
