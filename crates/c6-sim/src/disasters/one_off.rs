//! Fires and meteors each have a single-plot footprint. Fire propagation
//! creates new events immediately, but only the old fires tick this round.
use super::{damage, events::roll};
use crate::GameEvent;
use crate::WorldMut;
use crate::state::{GameState, disasters::Occurrence};
use c6_core::{EntityId, PlotId};
use c6_rules::{
    CompiledRules, Feature, GovernorPromotion, Terrain,
    disasters::{Effect, ONE_OFFS, Severity, Source},
};

pub(super) fn candidates(r: &CompiledRules, s: &GameState) -> [(Source, u32); 3] {
    let climate = s.climate();
    let warming = climate.temperature_change(r, s.game_speed());
    ONE_OFFS.map(|source| {
        let weight = if r.content.maya_gran_colombia {
            source.one_off_weight(
                climate.disasters.intensity,
                s.board().plot_count() as u32,
                warming,
            )
        } else {
            0
        };
        (source, weight)
    })
}

fn valid(s: &GameState, source: Source, p: PlotId) -> bool {
    let b = s.board();
    b.is_passable_land(p)
        && if source == Source::MeteorShower {
            // Tundra is a valid improvement host but absent from the event terrain table.
            b.owner(p).is_none()
                && matches!(
                    b.terrain(p),
                    Terrain::Grassland | Terrain::Plains | Terrain::Snow | Terrain::Desert
                )
        } else {
            source.ignition(b.feature(p))
        }
}

pub(super) fn start(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    source: Source,
    events: &mut Vec<GameEvent>,
) {
    let sites: Vec<_> = (0..w.state().board().plot_count())
        .map(PlotId::from_index)
        .filter(|&p| valid(w.state(), source, p))
        .collect();
    let p = if sites.is_empty() {
        PlotId::NONE
    } else {
        sites[roll(w, sites.len() as u32) as usize]
    };
    initiate(r, w, source, p, false, events);
}

fn initiate(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    source: Source,
    p: PlotId,
    spread: bool,
    events: &mut Vec<GameEvent>,
) {
    let mut record = Occurrence::new(w.state().turn(), source, Severity::Major, p);
    record.spread = spread;
    if source != Source::MeteorShower {
        record.end_turn += 9;
    }
    let location = p.is_some().then(|| w.state().disaster_location(p));
    if p.is_some() {
        effects(r, w, &mut record, events);
    }
    w.edit_climate(|c| {
        let d = &mut c.disasters;
        if let Some(location) = location {
            d.locations.push((d.history.len(), location));
        }
        if p.is_some() && source != Source::MeteorShower {
            d.active_fires.push(d.history.len());
        }
        d.history.push(record);
    });
    if p.is_some() {
        events.push(GameEvent::Disaster(record));
    }
}

#[cfg(test)]
pub(crate) fn resume(r: &CompiledRules, w: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    resume_with_notices(r, w, events, &mut Default::default());
}

pub(super) fn resume_with_notices(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
    notices: &mut super::reports::Notices,
) {
    let s = w.state();
    let d = &s.climate().disasters;
    if d.active_fires.is_empty() {
        return;
    }
    let turn = s.turn();
    // Keep registration order. The registry may grow during a spread roll.
    let count = d.active_fires.len();
    let mut expired = false;
    for i in 0..count {
        let d = &w.state().climate().disasters;
        let original = d.history[d.active_fires[i]];
        if turn >= original.end_turn {
            expired = true;
            continue;
        }
        let age = turn - original.turn;
        if matches!(age, 1 | 2 | 6) {
            // Subsequent damage is reported separately. History records the initial footprint.
            let mut record = Occurrence::new(
                original.turn,
                original.source,
                original.severity,
                original.plot,
            );
            record.spread = original.spread;
            record.end_turn = original.end_turn;
            let from = events.len();
            effects(r, w, &mut record, events);
            events.push(GameEvent::Disaster(record));
            notices.collect(w.state(), &events[from..]);
        } else if age == 8 {
            // Regrowth is reported two turns after its yield is applied.
            notices.add(
                w.state(),
                Occurrence::new(
                    original.turn,
                    original.source,
                    original.severity,
                    original.plot,
                ),
            );
        }
    }
    if expired {
        w.edit_climate(|c| {
            let d = &mut c.disasters;
            d.active_fires.retain(|&idx| d.history[idx].end_turn > turn);
        });
    }
}

fn effects(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    record: &mut Occurrence,
    events: &mut Vec<GameEvent>,
) {
    let p = record.plot;
    let age = w.state().turn() - record.turn;
    let source = record.source;
    if let Some((feature, gain)) = source.succession(age)
        && w.state().board().is_passable_land(p)
    {
        // The guaranteed yield consumes a roll, even for the zero-amount ignition.
        roll(w, 100);
        let b = w.state().board();
        if b.natural_wonder(p).is_none()
            && !matches!(b.feature(p), Feature::Volcano | Feature::GeothermalFissure)
        {
            w.set_feature(p, feature);
            // Feature::Manager allocates even the zero-Food ignition row.
            w.add_fertility(p, gain);
            record.fertility_added += 1;
        }
    }
    let mut impact = damage::Impact::default();
    if age <= 2 {
        for effect in [
            Effect::Improvement,
            Effect::District,
            Effect::Population,
            Effect::Civilians,
            Effect::Land,
        ] {
            if effect == Effect::Population && age != 0 {
                continue;
            }
            roll(w, 100); // every active row has Percentage = 101
            damage::apply(r, w, p, effect, 50, record, &mut impact);
            if source == Source::MeteorShower && effect == Effect::District {
                break;
            }
        }
    }
    if source == Source::MeteorShower {
        if w.state().board().has_camp(p) {
            w.remove_camp(r, p);
        }
        w.place_meteor(p);
        record.fertility_added += 1;
    } else if matches!(age, 1 | 2) && roll(w, 100) < 50 {
        spread_fire(r, w, source, p, events);
    }
    impact.report(w, record);
}

pub(crate) fn spread_fire(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    source: Source,
    p: PlotId,
    events: &mut Vec<GameEvent>,
) {
    // One roll for the whole ring. Reinforced Materials stops entry into
    // a neighboring city plot, without suppressing a direct ignition.
    let ring: Vec<_> = w
        .state()
        .board()
        .geometry()
        .neighborhood(p, 1)
        .skip(1)
        .filter(|&q| valid(w.state(), source, q))
        .collect();
    for q in ring {
        let s = w.state();
        if s.board()
            .city_owner(q)
            .and_then(|id| s.cities().get(id))
            .is_some_and(|c| {
                s.players().get(c.owner).is_some_and(|player| {
                    player.has_established_promotion(c.id, GovernorPromotion::ReinforcedMaterials)
                })
            })
        {
            continue;
        }
        if valid(s, source, q) {
            initiate(r, w, source, q, true, events);
        }
    }
}

#[cfg(test)]
mod tests;
