//! XP2 rolls each damage row across all plots before advancing to the next.
//! The extended eruption ring instead rolls the whole table on each plot.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{ImprovementKind, PlayerId, PlotId};
use c6_rules::{
    CompiledRules, DistrictRole, Domain, FormationClass, GovernorPromotion,
    disasters::{Event, Severity, Source},
};
use c6_state::{GameState, StandingOrder, WorldMut, disasters::Occurrence};

use Effect::*;
use c6_rules::disasters::Effect;

/// Half-points charged to each owner by one random-event signal. A storm
/// issues one signal per footprint, even on a turn with several moves.
#[derive(Default)]
pub(super) struct Impact(Vec<(PlayerId, u32)>);

impl Impact {
    fn add(&mut self, id: PlayerId, amount: u32) {
        if amount == 0 {
            return;
        }
        if let Some((_, total)) = self.0.iter_mut().find(|(p, _)| *p == id) {
            *total += amount;
        } else {
            self.0.push((id, amount));
        }
    }

    pub(super) fn report(mut self, w: &mut WorldMut<'_>, source: Source, severity: Severity) {
        self.0.sort_unstable_by_key(|(id, _)| id.index());
        for (id, amount) in self.0 {
            // The gossip handler uses a strict comparison, unlike aid.
            if amount > 8 {
                gossip::notify(w, Gossip::Disaster(source, severity), id, None);
            }
            crate::diplomacy::congress::emergency::disaster(w, id, amount);
        }
    }
}

pub(super) fn resolve(
    r: &CompiledRules,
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
    for (kind, chance) in rows {
        if !included(kind) {
            continue;
        }
        for &p in targets {
            let s = w.state();
            if event.source == Source::River
                && s.board()
                    .owner(p)
                    .and_then(|id| s.players().get(id))
                    .and_then(|p| r.leader(p.leader))
                    .is_some_and(|l| l.avoids_floods)
            {
                continue;
            }
            if w.gameplay_rng().below(100) < chance {
                apply(r, w, p, kind, event.damage, record, impact);
            }
        }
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
                apply(r, w, p, kind, event.damage, record, impact);
            }
        }
        if let Some(city) = w.state().board().city_owner(p) {
            crate::economy::reassign_citizens(r, w, city);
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

pub(super) fn axial_radius_two(b: &c6_state::Board, center: PlotId) -> Vec<PlotId> {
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
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    p: PlotId,
    kind: Effect,
    base: i16,
    record: &mut Occurrence,
    impact: &mut Impact,
) {
    if matches!(kind, Land | Naval | Civilians) {
        record.units_lost += units(r, w, p, kind, base, record.source, impact);
        return;
    }
    let previous = record.tiles_damaged;
    let owner = w.state().board().owner(p);
    tile(r, w, p, kind, base, record, impact);
    if let Some(id) = owner {
        impact.add(id, record.tiles_damaged - previous);
    }
}

fn tile(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    p: PlotId,
    kind: Effect,
    base: i16,
    record: &mut Occurrence,
    impact: &mut Impact,
) {
    let s = w.state();
    let b = s.board();
    let Some(city) = b.city_owner(p).and_then(|id| s.cities().get(id)) else {
        return;
    };
    let id = city.id;
    if kind == Population {
        if city.population > 1 {
            impact.add(city.owner, 2);
            crate::progression::religion::benefits::change(r, w, id, |c| c.population -= 1);
            record.population_lost += 1;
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
                w.set_improvement(p, ImprovementKind::NONE);
                // PlayerRandomDamageArray omits specific destruction (slot 3).
                record.tiles_damaged += u32::from(record.source != Source::Drought);
            } else {
                w.damage_improvement(p);
                // Specific improvement pillage (slot 2) is counted twice.
                if kind == Improvement {
                    record.tiles_damaged += if record.source == Source::Drought {
                        2
                    } else {
                        1
                    };
                }
            }
            // Player::Resources handles the improvement signal before
            // subsequent damage rows can change population or ownership.
            crate::economy::site_supply_changed(r, w, p);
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
                w.pillage_building(id, k);
                record.tiles_damaged += 1;
            }
        }
        District
            if d.completed && !center && b.wonder_site(p).is_none() && b.wonder(p).is_none() =>
        {
            record.tiles_damaged += 1;
            super::pillage_district(r, w, district)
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
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    p: PlotId,
    effect: Effect,
    base: i16,
    source: Source,
    impact: &mut Impact,
) -> u32 {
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
                civilian && !def.great_person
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
        // Losing a Settler can remove the rest of this seat's roster.
        if w.state().units().get(id).is_none() {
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
            crate::lifecycle::destroy_unit(r, w, id);
            killed += 1;
        } else {
            w.take_waypoints(id);
            w.edit_unit(id, |u| {
                u.hp -= damage;
                u.standing_order = StandingOrder::None;
                u.fortified_turns = 0;
            });
        }
    }
    if let Some(owner) = affected {
        impact.add(owner, killed * 2);
    }
    killed
}

pub(super) fn weather(
    r: &CompiledRules,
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
                .is_some_and(|k| r.improvement(k).drought_vulnerable)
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
        apply(r, w, p, kind, base, record, impact);
    }
}

#[test]
fn flood_damage_visits_stacked_units_in_arrival_order_and_reports_to_last_target() {
    use crate::{Simulator, world::spawn_unit};
    use c6_rules::stock_rules;
    let (r, ids) = stock_rules();
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[c6_rules::Leader::Trajan, c6_rules::Leader::QinShiHuang],
    )
    .snapshot();
    let mut log = c6_state::DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let p = PlotId::new(429);
    let support = spawn_unit(r, &mut w, b, ids.battering_ram, p, None);
    let warrior = spawn_unit(r, &mut w, a, ids.warrior, p, None);
    w.edit_unit(warrior, |u| u.hp = 1);
    w.move_unit(support, PlotId::new(385));
    w.move_unit(support, p);
    let mut stream = w.state().rng().gameplay;
    stream.below(20);
    let hp = 70 - stream.below(20) as i16;
    let mut impact = Impact::default();
    assert_eq!(units(r, &mut w, p, Land, 30, Source::River, &mut impact), 1);
    assert_eq!(w.state().rng().gameplay, stream);
    assert!(w.state().units().get(warrior).is_none());
    assert_eq!(w.state().units().get(support).unwrap().hp, hp);
    assert_eq!(impact.0, [(b, 2)]);
}

#[test]
fn extreme_hurricane_rolls_once_for_the_ship_and_sinks_its_remote_patrol_with_the_deck() {
    use crate::{Simulator, world::spawn_unit};
    use c6_rules::{Leader, stock_rules, weather::STORMS};
    use c6_state::air::Base;
    let (r, i) = stock_rules();
    let event = STORMS
        .into_iter()
        .find(|e| e.source == Source::Hurricane && e.severity == Severity::Extreme)
        .unwrap();
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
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
    let mut log = c6_state::DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let ship = spawn_unit(r, &mut w, a, i.aircraft_carrier, port, None);
    let deck = spawn_unit(r, &mut w, a, i.bomber, port, None);
    let patrol = spawn_unit(r, &mut w, a, i.fighter, port, None);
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
        weather(r, &mut w, port, event, 100, &mut record, &mut impact);
        assert_eq!(rng, w.state().rng().gameplay);
        if hit == 1 {
            assert_eq!(w.state().units().get(ship).unwrap().hp, 100 - loss);
            for id in [deck, patrol] {
                assert_eq!(w.state().units().get(id).unwrap().hp, 100);
            }
        }
    }
    assert_eq!(record.units_lost, 1);
    assert_eq!(impact.0, [(a, 2)]);
    for id in [ship, deck, patrol] {
        assert!(w.state().units().get(id).is_none());
        assert!(w.state().flight(id).is_none());
    }
}
