//! XP2 separates the regular event's live affected cities from the
//! casualties and nearby place names in historical records.
use super::{events, weather};
use crate::WorldMut;
use crate::state::GameState;
use crate::state::{
    PlayerKind,
    disasters::Occurrence,
    intelligence::{Knowledge, KnownDisaster},
};
use c6_core::{CityId, EntityId, PlayerId, PlotId};
use c6_rules::{disasters::Source, weather::STORMS};

/// RandomEvents::GetCurrentAffectedCities uses today's ownership and
/// footprint, independent of mitigation and successful damage rolls.
pub fn current_affected_cities(s: &GameState) -> Vec<CityId> {
    use Source::*;
    let Some(event) = s.current_random_event() else {
        return vec![];
    };
    let ds = &s.climate().disasters;
    let b = s.board();
    let mut cities = Vec::new();
    let mut visit = |p| {
        if b.owner(p).is_some()
            && let Some(id) = b.city_owner(p)
            && !cities.contains(&id)
        {
            cities.push(id);
        }
    };
    match event.source {
        Blizzard | Dust | Tornado | Hurricane => {
            // XP2 asks for the first active storm, even if an older one
            // is still moving on the turn a second storm forms.
            if let Some(storm) = ds.storms.iter().find(|x| x.active) {
                let e = &ds.history[storm.history];
                if let Some(row) = STORMS
                    .iter()
                    .find(|row| row.source == e.source && row.severity == e.severity)
                {
                    weather::footprint(b, e.current, row.hexes)
                        .into_iter()
                        .for_each(visit);
                }
            }
        }
        River if event.current.is_some() => {
            if let Some(river) = b
                .floodplain_rivers(event.current)
                .iter()
                .min_by_key(|f| f.river)
                .and_then(|f| ds.river(f.river))
            {
                events::floodplains(s, river).for_each(visit);
            }
        }
        Volcano | Vesuvius | Kilimanjaro | Eyjafjallajokull if event.current.is_some() => {
            if let Some(site) = s.volcano_at(event.current) {
                if b.natural_wonder(site.plot).is_none() {
                    // StoreVolcanoData includes the cone, water and impassable
                    // neighbors in IterateNeighbors order, before any damage.
                    b.geometry().neighborhood(site.plot, 1).for_each(visit);
                } else {
                    // GetAffectedNaturalWonderPlots uses the rim index as
                    // direction on all six iterations. Cities deduplicate.
                    for (i, rim) in std::iter::once(site.plot)
                        .chain(events::other_rims(b, site.plot))
                        .enumerate()
                    {
                        if let Some(&p) = b.geometry().neighbors_raw(rim).get(i)
                            && p.is_some()
                            && !b.is_impassable(p)
                            && b.has_feature(p)
                        {
                            visit(p);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    cities
}

/// Discovery, including terrain now under fog, is tested only at the
/// moment of observation. Later exploration cannot expose a past event.
pub(super) fn discovered(
    w: &mut WorldMut<'_>,
    plots: &[PlotId],
    mut update: impl FnMut(&mut Knowledge),
) {
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        if let Some(p) = w.state().players().get(id)
            && p.alive
            && p.kind == PlayerKind::Major
            && plots.iter().any(|q| p.discovered.contains(q.index()))
        {
            update(w.intelligence_mut().observer_mut(id));
        }
    }
}

pub(super) fn remember(
    w: &mut WorldMut<'_>,
    plots: &[PlotId],
    event: Occurrence,
    prevention: Option<PlotId>,
) {
    let observed = w.state().turn();
    let location = matches!(
        event.source,
        Source::ForestFire | Source::RainforestFire | Source::MeteorShower
    )
    .then(|| w.state().disaster_location(event.plot));
    discovered(w, plots, |k| {
        let fact = KnownDisaster {
            observed,
            event,
            prevention,
            location: location.clone(),
        };
        if let Some(old) = k
            .disasters
            .iter_mut()
            .find(|d| d.event.plot == event.plot && d.event.source == event.source)
        {
            *old = fact;
        } else {
            k.disasters.push(fact);
        }
    });
}
pub(super) fn eruption(w: &mut crate::WorldMut<'_>, event: Occurrence) {
    let s = w.state();
    // Stop on the first rim revealed to anyone, even if the issuer only knows another rim.
    let anchor = std::iter::once(event.plot)
        .chain(events::other_rims(s.board(), event.plot))
        .find(|plot| {
            s.players().iter().any(|(_, p)| {
                p.alive && p.kind == PlayerKind::Major && p.discovered.contains(plot.index())
            })
        });
    if let Some(anchor) = anchor {
        remember(
            w,
            &[anchor],
            Occurrence {
                plot: anchor,
                current: anchor,
                ..event
            },
            None,
        );
    }
}
#[derive(Default)]
pub(super) struct FireDamage(Vec<Occurrence>);
impl FireDamage {
    pub(super) fn new_occurrences(&mut self, s: &GameState, start: usize) {
        for &e in &s.climate().disasters.history[start..] {
            if e.plot.is_some() {
                self.add(s, e);
            }
        }
    }

    pub(super) fn add(&mut self, s: &GameState, e: Occurrence) {
        let radius = match (e.source, s.turn() - e.turn) {
            (Source::ForestFire | Source::RainforestFire, 0 | 2 | 8) => 4,
            (Source::MeteorShower, 0) => 0,
            _ => return,
        };
        // SendNotification takes the last matching notification row
        // within the compilation radius, keeping its original center.
        if let Some(group) = self.0.iter_mut().rev().find(|n| {
            n.source == e.source
                && n.turn == e.turn
                && s.board().geometry().distance(n.plot, e.plot) <= radius
        }) {
            group.tiles_damaged += e.tiles_damaged;
            group.population_lost += e.population_lost;
            group.units_lost += e.units_lost;
            group.fertility_added += e.fertility_added;
        } else {
            self.0.push(e);
        }
    }

    pub(super) fn record(self, w: &mut WorldMut<'_>) {
        for event in self.0 {
            remember(w, &[event.plot], event, None);
        }
    }
}
