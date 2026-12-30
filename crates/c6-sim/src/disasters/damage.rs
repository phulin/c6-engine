//! XP2 rolls each damage row across all plots before advancing to the next.
//! The extended eruption ring instead rolls the whole table on each plot.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, disasters::Occurrence};
#[cfg(test)]
use c6_core::UnitKind;
use c6_core::{PlayerId, PlotId};
use c6_rules::{
    DistrictRole, Domain, FormationClass, GovernorPromotion,
    disasters::{Event, Severity, Source},
};

use Effect::*;
use c6_rules::disasters::Effect;

/// XP2 aggregates damage per player, then queries the living roster once
/// per signal. A moving storm can issue several signals in one turn.
#[derive(Default, Debug, PartialEq)]
struct Losses {
    tiles: u32,
    population: u32,
    units: u32,
}

#[derive(Default)]
pub(super) struct Impact(Vec<(PlayerId, Losses)>);

impl Impact {
    fn owner(&mut self, id: PlayerId) -> &mut Losses {
        let i = self
            .0
            .iter()
            .position(|(p, _)| *p == id)
            .unwrap_or_else(|| {
                self.0.push((id, Losses::default()));
                self.0.len() - 1
            });
        &mut self.0[i].1
    }

    pub(super) fn report(mut self, w: &mut WorldMut<'_>, record: &mut Occurrence) {
        self.0.sort_unstable_by_key(|(id, _)| id.index());
        for (id, loss) in self.0 {
            let Some(player) = w.state().players().get(id).filter(|p| p.alive) else {
                continue;
            };
            record.tiles_damaged += loss.tiles;
            record.population_lost += loss.population;
            record.units_lost += loss.units;
            // SendSignal includes every living seat in the historical
            // totals, but only majors receive OnPlayerHitByRandomEvent.
            if player.kind != crate::state::PlayerKind::Major {
                continue;
            }
            let amount = loss.tiles + 2 * (loss.population + loss.units);
            // The gossip handler uses a strict comparison, unlike aid.
            if amount > 8 {
                gossip::notify(
                    w,
                    Gossip::Disaster(record.source, record.severity),
                    id,
                    None,
                );
            }
            crate::diplomacy::congress::emergency::disaster(w, id, amount);
        }
    }
}

pub(super) fn resolve(
    w: &mut WorldMut<'_>,
    event: Event,
    targets: &[PlotId],
    record: &mut Occurrence,
    impact: &mut Impact,
) {
    let rows = [
        (Destroy, event.destruction),
        (Improvement, 100),
        (District, event.destruction),
        (Building, 100),
        (Population, event.casualties),
        (Civilians, event.casualties),
        (Land, 100),
        (Garrison, 100),
        (Walls, 100),
    ];
    let included =
        |kind| event.severity != Severity::Minor || matches!(kind, Improvement | Building);
    let mut first_eruption_row = event.source != Source::River;
    for (kind, chance) in rows {
        if !included(kind) {
            continue;
        }
        for &p in targets {
            // EruptVolcano removes the deposit immediately before this
            // plot's roll, even if damage is prevented. Later rows find
            // it gone. The extra range pass never removes resources.
            if first_eruption_row
                && w.state()
                    .board()
                    .resource(p)
                    .is_some_and(|k| w.rules().resource(k).class == c6_rules::ResourceClass::Bonus)
            {
                w.set_resource(p, c6_core::ResourceKind::NONE);
                if w.state().board().owner(p).is_some() {
                    crate::economy::reconcile_resource_changes(w);
                }
            }
            if w.gameplay_rng().below(100) < chance {
                apply(w, p, kind, event.damage, record, impact);
            }
        }
        first_eruption_row = false;
    }
    if event.source != Source::Volcano || !w.state().climate().disasters.intensity.extra_range() {
        return;
    }
    for p in second_ring(w.state(), record.plot) {
        for (kind, chance) in rows {
            if !included(kind) {
                continue;
            }
            let chance = if event.severity == Severity::Extreme {
                chance * 30 / 100
            } else {
                0
            };
            if w.gameplay_rng().below(100) < chance {
                apply(w, p, kind, event.damage, record, impact);
            }
        }
    }
}

fn second_ring(s: &GameState, center: PlotId) -> Vec<PlotId> {
    let b = s.board();
    axial_radius_two(b, center)
        .into_iter()
        .filter(|&p| {
            b.geometry().distance(center, p) == 2
                && (b.is_passable_land(p) || b.is_navigable_water(p))
        })
        .collect()
}

pub(super) fn axial_radius_two(b: &crate::state::Board, center: PlotId) -> Vec<PlotId> {
    let g = b.geometry();
    let origin = g.coord(center);
    let mut plots = Vec::with_capacity(19);
    for dx in -2_i32..=2 {
        for dy in -2_i32..=2 {
            let y = i32::from(origin.y) + dy;
            if (dx + dy).abs() > 2 || !(0..i32::from(g.height())).contains(&y) {
                continue;
            }
            let mut x = i32::from(origin.x) - i32::from(origin.y) / 2 + dx + y / 2;
            if g.wrap_x() {
                x = x.rem_euclid(i32::from(g.width()));
            }
            if let Some(p) = g.plot_at(x as u16, y as u16) {
                plots.push(p);
            }
        }
    }
    plots
}

pub(super) fn apply(
    w: &mut WorldMut<'_>,
    p: PlotId,
    kind: Effect,
    base: i16,
    record: &mut Occurrence,
    impact: &mut Impact,
) {
    let r = w.rules();
    if matches!(kind, Land | Naval | Civilians) {
        units(w, p, kind, base, record.source, impact);
        return;
    }
    let s = w.state();
    let b = s.board();
    let Some(city) = b.city_owner(p).and_then(|id| s.cities().get(id)) else {
        return;
    };
    let id = city.id;
    let owner = city.owner;
    if kind == Population {
        if city.population > 1 {
            impact.owner(owner).population += 1;
            crate::progression::religion::benefits::change(w, id, |c| c.population -= 1);
        }
        return;
    }
    if s.players().get(city.owner).is_some_and(|owner| {
        owner.has_established_promotion(id, GovernorPromotion::ReinforcedMaterials)
    }) {
        return;
    }
    if matches!(kind, Destroy | Improvement) {
        if let Some(k) = b.improvement(p) {
            if kind == Destroy && !r.improvement(k).disaster_resistant {
                w.remove_improvement(p);
                // PlayerRandomDamageArray omits specific destruction (slot 3).
                if record.source != Source::Drought {
                    impact.owner(owner).tiles += 1;
                }
            } else {
                w.damage_improvement(p);
                // Specific improvement pillage (slot 2) is counted twice.
                if kind == Improvement {
                    impact.owner(owner).tiles += if record.source == Source::Drought {
                        2
                    } else {
                        1
                    };
                }
            }
            // Player::Resources handles the improvement signal before
            // subsequent damage rows can change population or ownership.
            crate::economy::site_supply_changed(w, p);
        }
        return;
    }
    let Some(d) = b.district(p).and_then(|id| s.districts().get(id)) else {
        return;
    };
    let district = d.id;
    let center = r.district(d.kind).role == DistrictRole::Center;
    match kind {
        Building => {
            if let Some(k) = crate::economy::actions::pillageable_building(r, city, d)
                && r.building(k).pillageable
            {
                crate::progression::government::pillage_building(w, id, k);
                impact.owner(owner).tiles += 1;
            }
        }
        District
            if d.completed && !center && b.wonder_site(p).is_none() && b.wonder(p).is_none() =>
        {
            impact.owner(owner).tiles += 1;
            super::pillage_district(w, district)
        }
        Garrison | Walls if d.completed => {
            let wall = kind == Walls;
            let capacity = city.outer_max_hp;
            let outer = crate::combat::district_outer_hp(d, capacity);
            let eligible = match (wall, center) {
                (true, true) => city.outer_hp > 0,
                (false, true) => city.max_hp > 0,
                (true, false) => outer > 0,
                (false, false) => d.max_hp > 0,
            };
            if eligible {
                let loss = base + w.gameplay_rng().below(record.source.damage_span()) as i16;
                if loss > 0 {
                    let turn = w.state().turn();
                    w.edit_district(district, |d| d.last_damage_turn = Some(turn));
                }
                let reduce = |hp: &mut i16| *hp = (*hp - loss).max(0);
                if center {
                    w.edit_city(id, |c| {
                        reduce(if wall { &mut c.outer_hp } else { &mut c.hp })
                    });
                } else {
                    w.edit_district(district, |d| {
                        if wall {
                            d.outer_max_hp = capacity;
                            d.outer_hp = outer;
                            reduce(&mut d.outer_hp);
                        } else {
                            reduce(&mut d.hp)
                        }
                    });
                }
            }
        }
        _ => {}
    }
}

fn units(
    w: &mut WorldMut<'_>,
    p: PlotId,
    effect: Effect,
    base: i16,
    source: Source,
    impact: &mut Impact,
) {
    let r = w.rules();
    let civilians = effect == Civilians;
    let domain = if effect == Naval {
        Domain::Sea
    } else {
        Domain::Land
    };
    let mut targets: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(id, u)| {
            if u.plot != p {
                return None;
            }
            let def = r.unit(u.kind);
            // Both KillCivilian and DamageUnit use the primary map layer.
            if !def.on_primary_layer() {
                return None;
            }
            let civilian = def.formation == FormationClass::Civilian;
            let hit = if civilians {
                civilian && !def.retreats_when_captured()
            } else {
                !civilian && def.domain == domain
            };
            hit.then_some((id, u.hp, u.owner))
        })
        .collect();
    targets.sort_unstable_by_key(|&(id, _, _)| w.state().arrival_order(id));
    // DealEventDamage attributes each row's entire kill count to its
    // final affected player, including a surviving support unit.
    let mut affected = None;
    let mut killed = 0;
    for (id, hp, owner) in targets {
        // KillCivilian snapshots the victims and last owner before any
        // deaths. Losing a Settler can then clear the rest of that roster.
        if !civilians && w.state().units().get(id).is_none() {
            continue;
        }
        let mut damage = if civilians {
            hp
        } else {
            base + w.gameplay_rng().below(source.damage_span()) as i16
        };
        if source == Source::Hurricane {
            let s = w.state();
            let divine = |id| {
                s.players()
                    .get(id)
                    .and_then(|p| r.leader(p.leader))
                    .is_some_and(|l| l.divine_wind)
            };
            if divine(owner) {
                if civilians {
                    continue;
                }
                damage = 0;
            } else if !civilians
                && let Some(host) = s.board().owner(p)
                && s.is_at_war(owner, host)
                && divine(host)
            {
                damage *= 2;
            }
        }
        affected = Some(owner);
        if damage >= hp {
            crate::lifecycle::destroy_unit(w, id);
            killed += 1;
        } else {
            // DamageUnit clears the operation and wakes the survivor.
            // No placement occurs, so accumulated fortification survives.
            crate::movement::orders::clear(w, id, true);
            w.edit_unit(id, |u| u.hp -= damage);
        }
    }
    if let Some(owner) = affected.filter(|_| killed > 0) {
        impact.owner(owner).units += killed;
    }
}

pub(super) fn weather(
    w: &mut WorldMut<'_>,
    p: PlotId,
    event: c6_rules::weather::Weather,
    strength: u32,
    record: &mut Occurrence,
    impact: &mut Impact,
) {
    for (row, kind) in [
        Destroy,
        Improvement,
        District,
        Building,
        Population,
        Civilians,
        Land,
        Naval,
    ]
    .into_iter()
    .enumerate()
    {
        if event.damage[row] == 0 {
            continue;
        }
        let chance = if event.lowland_override(row) && w.state().board().lowland(p).is_some() {
            100
        } else {
            event.damage[row] * strength / 100
        };
        if w.gameplay_rng().below(100) >= chance {
            continue;
        }
        if event.source == Source::Drought
            && !w
                .state()
                .board()
                .improvement(p)
                .is_some_and(|k| w.rules().improvement(k).drought_vulnerable)
        {
            continue;
        }
        let base = if kind == Naval
            && event.source == Source::Hurricane
            && event.severity == Severity::Extreme
        {
            60
        } else {
            40
        };
        apply(w, p, kind, base, record, impact);
    }
}

#[test]
fn flood_damage_visits_stacked_units_in_arrival_order_and_reports_to_last_target() {
    use crate::{Simulator, world::spawn_unit};

    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[c6_rules::Leader::Trajan, c6_rules::Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let p = PlotId::new(429);
    let support = spawn_unit(&mut w, b, UnitKind::BatteringRam, p, None);
    let warrior = spawn_unit(&mut w, a, UnitKind::Warrior, p, None);
    w.edit_unit(warrior, |u| u.hp = 1);
    w.move_unit(support, PlotId::new(385));
    w.move_unit(support, p);
    let mut stream = w.state().rng().gameplay;
    stream.below(20);
    let hp = 70 - stream.below(20) as i16;
    let mut impact = Impact::default();
    units(&mut w, p, Land, 30, Source::River, &mut impact);
    assert_eq!(w.state().rng().gameplay, stream);
    assert!(w.state().units().get(warrior).is_none());
    assert_eq!(w.state().units().get(support).unwrap().hp, hp);
    assert_eq!(
        impact.0,
        [(
            b,
            Losses {
                units: 1,
                ..Default::default()
            }
        )]
    );
}

#[test]
fn extreme_hurricane_rolls_once_for_the_ship_and_sinks_its_remote_patrol_with_the_deck() {
    use crate::state::air::Base;
    use crate::{Simulator, world::spawn_unit};
    use c6_rules::{Leader, weather::STORMS};
    let event = STORMS
        .into_iter()
        .find(|e| e.source == Source::Hurricane && e.severity == Severity::Extreme)
        .unwrap();
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let b = s.board();
    let port = (0..b.plot_count())
        .map(|p| PlotId::new(p as u32))
        .find(|&p| b.is_navigable_water(p) && b.owner(p).is_none())
        .unwrap();
    let at = b
        .geometry()
        .neighborhood(port, 1)
        .find(|&p| p != port)
        .unwrap();
    let a = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ship = spawn_unit(&mut w, a, UnitKind::AircraftCarrier, port, None);
    let deck = spawn_unit(&mut w, a, UnitKind::Bomber, port, None);
    let patrol = spawn_unit(&mut w, a, UnitKind::Fighter, port, None);
    for id in [deck, patrol] {
        w.base_aircraft(id, Base::Carrier(ship));
    }
    w.patrol(patrol, Some(at));
    let mut record = Occurrence::new(w.state().turn(), event.source, event.severity, port);
    let mut impact = Impact::default();
    let mut rng = w.state().rng().gameplay;
    for hit in 1..=2 {
        for _ in 0..8 {
            rng.below(100);
        }
        let loss = 60 + rng.below(20) as i16;
        weather(&mut w, port, event, 100, &mut record, &mut impact);
        assert_eq!(rng, w.state().rng().gameplay);
        if hit == 1 {
            assert_eq!(w.state().units().get(ship).unwrap().hp, 100 - loss);
            for id in [deck, patrol] {
                assert_eq!(w.state().units().get(id).unwrap().hp, 100);
            }
        }
    }
    impact.report(&mut w, &mut record);
    assert_eq!(record.units_lost, 1);
    for id in [ship, deck, patrol] {
        assert!(w.state().units().get(id).is_none());
        assert!(w.state().flight(id).is_none());
    }
}

#[cfg(test)]
mod survival;

#[test]
fn drought_revealed_neighbor_and_minor_losses_have_distinct_audiences() {
    use crate::state::{
        Board, Player, PlayerKind,
        intelligence::{Contact, Occurrence as News},
    };
    use c6_rules::{Terrain, stock_rules, weather::DROUGHTS};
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
    let [actor, observer, minor] = [PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState]
        .map(|kind| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                96,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                c6_core::GovernmentKind::Chiefdom,
            ))
        });
    for id in [observer, minor] {
        w.update_player_sight(id, |v, _, _| {
            v.discovered.insert(41);
        });
    }
    for id in [actor, minor] {
        w.intelligence_mut().record(
            observer,
            id,
            Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        );
    }
    let mut events = vec![];
    super::weather::start_at(&mut w, DROUGHTS[0], PlotId::new(40));
    events.extend(w.runtime_mut().take_notices());
    let mut record = w.state().climate().disasters.history[0];
    let recipients: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            crate::Notice::WeatherNotice {
                recipient,
                history: 0,
                event,
            } => {
                assert_eq!(*event, record);
                Some(*recipient)
            }
            _ => None,
        })
        .collect();
    assert_eq!(recipients, [observer]);
    let mut impact = Impact::default();
    impact.owner(actor).tiles = 9;
    impact.owner(minor).tiles = 9;
    impact.report(&mut w, &mut record);
    assert_eq!(record.tiles_damaged, 18);
    let subjects: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|e| match e {
            News::Incident(item) if matches!(item.kind, Gossip::Disaster(..)) => Some(item.subject),
            _ => None,
        })
        .collect();
    assert_eq!(subjects, [actor]);
}
