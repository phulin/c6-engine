//! XP2 separates the regular event's live affected cities from the
//! casualties and nearby place names in historical records.
use super::{events, weather};
use crate::Notice;
use crate::state::{
    GameState, PlayerKind,
    disasters::{EventLocation, Occurrence},
};
use c6_core::{CityId, PlayerId, PlotId};
use c6_rules::{disasters::Source, weather::STORMS};
use serde::{Deserialize, Serialize};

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

fn revealed_majors(s: &GameState, plot: PlotId) -> impl Iterator<Item = PlayerId> + '_ {
    s.players().iter().filter_map(move |(id, p)| {
        (p.alive && p.kind == PlayerKind::Major && p.discovered.contains(plot.index()))
            .then_some(id)
    })
}

pub(super) fn activity(w: &mut crate::WorldMut<'_>, plot: PlotId, active: bool) {
    let (s, rt) = w.split();
    for recipient in revealed_majors(s, plot) {
        rt.output.notify(
            recipient,
            Notice::VolcanoActivityNotice {
                recipient,
                plot,
                active,
            },
        );
    }
}

pub(super) fn eruption(w: &mut crate::WorldMut<'_>, event: Occurrence) {
    let (s, rt) = w.split();
    // Stop on the first rim revealed to anyone, even if the issuer only knows another rim.
    for anchor in std::iter::once(event.plot).chain(events::other_rims(s.board(), event.plot)) {
        let mut recipients = revealed_majors(s, anchor).peekable();
        if recipients.peek().is_none() {
            continue;
        }
        for recipient in recipients {
            rt.output.notify(
                recipient,
                Notice::EruptionNotice {
                    recipient,
                    anchor,
                    event: Occurrence {
                        plot: anchor,
                        current: anchor,
                        ..event
                    },
                },
            );
        }
        break;
    }
}

/// A flood's summary is anchored on the first bank, but discovery
/// of any floodplain on this river is enough to receive it.
pub(super) fn flood(
    w: &mut crate::WorldMut<'_>,
    event: Occurrence,
    banks: &[PlotId],
    prevention: Option<PlotId>,
) {
    let (s, rt) = w.split();

    for (recipient, player) in s.players().iter() {
        if player.alive
            && player.kind == PlayerKind::Major
            && banks.iter().any(|p| player.discovered.contains(p.index()))
        {
            rt.output.notify(
                recipient,
                Notice::FloodNotice {
                    recipient,
                    event,
                    prevention,
                },
            );
        }
    }
}

/// XP2 reports only the first avoided bank and checks that plot alone.
pub(super) fn avoidance(
    w: &mut crate::WorldMut<'_>,
    plot: PlotId,
    owner: PlayerId,
    severity: c6_rules::disasters::Severity,
) {
    let (s, rt) = w.split();

    for (recipient, player) in s.players().iter() {
        if player.alive
            && player.kind == PlayerKind::Major
            && player.discovered.contains(plot.index())
        {
            rt.output.notify(
                recipient,
                Notice::FloodAvoided {
                    recipient,
                    plot,
                    owner,
                    severity,
                },
            );
        }
    }
}

/// A compiled one-off notification. The anchor needs to have been
/// revealed, even when a different tile contributed all the casualties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisasterNotice {
    pub recipient: PlayerId,
    pub source: Source,
    pub plot: PlotId,
    pub location: EventLocation,
    pub age: u32,
    pub tiles_damaged: u32,
    pub population_lost: u32,
    pub units_lost: u32,
    pub fertility_added: i32,
}

#[derive(Default)]
pub(super) struct Notices(Vec<Occurrence>);
impl Notices {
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

    pub(super) fn send(self, w: &mut crate::WorldMut<'_>) {
        let (s, rt) = w.split();

        for e in self.0 {
            let location = s.disaster_location(e.plot);
            for (recipient, p) in s.players().iter() {
                if p.alive && p.kind == PlayerKind::Major && p.discovered.contains(e.plot.index()) {
                    rt.output.notify(
                        recipient,
                        Notice::DisasterNotice(DisasterNotice {
                            recipient,
                            source: e.source,
                            plot: e.plot,
                            location: location.clone(),
                            age: s.turn() - e.turn,
                            tiles_damaged: e.tiles_damaged,
                            population_lost: e.population_lost,
                            units_lost: e.units_lost,
                            fertility_added: e.fertility_added,
                        }),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Board, Player};
    use c6_rules::{Terrain, disasters::Severity, stock_rules};

    #[test]
    fn compiled_fire_reports_use_last_anchor_revealed_to_each_major() {
        let r = stock_rules();
        let mut state = GameState::new(
            1,
            2,
            200,
            Board::new(12, 8, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_turn(10);
        let first = PlotId::new(25);
        let second = PlotId::new(31);
        let overlap = PlotId::new(28);
        for (kind, plot) in [
            (PlayerKind::Major, first),
            (PlayerKind::Major, second),
            (PlayerKind::Major, overlap),
            (PlayerKind::CityState, first),
        ] {
            let id = w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                96,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                c6_core::GovernmentKind::Chiefdom,
            ));
            w.update_player_sight(id, |v, _, _| {
                v.discovered.insert(plot.index());
            });
        }
        let mut pending = Notices::default();
        for (plot, turn, source) in [
            (first, 10, Source::ForestFire),
            (second, 10, Source::ForestFire),
            (overlap, 10, Source::ForestFire),
            (second, 10, Source::RainforestFire),
            (first, 9, Source::ForestFire),
            (first, 8, Source::ForestFire),
            (first, 4, Source::ForestFire),
            (first, 2, Source::ForestFire),
            (first, 10, Source::MeteorShower),
        ] {
            let mut e = Occurrence::new(turn, source, Severity::Major, plot);
            e.population_lost = u32::from(plot == overlap);
            pending.add(w.state(), e);
        }
        pending.send(&mut w);
        let reports = w.runtime_mut().take_notices();
        let summary: Vec<_> = reports
            .iter()
            .map(|msg| {
                let Notice::DisasterNotice(n) = msg else {
                    panic!()
                };
                assert_eq!(n.location, EventLocation::Continent(0));
                (n.recipient.index(), n.age, n.source, n.population_lost)
            })
            .collect();
        use Source::*;
        assert_eq!(
            summary,
            [
                (0, 0, ForestFire, 0),
                (1, 0, ForestFire, 1),
                (1, 0, RainforestFire, 0),
                (0, 2, ForestFire, 0),
                (0, 8, ForestFire, 0),
                (0, 0, MeteorShower, 0)
            ]
        );
    }
}
