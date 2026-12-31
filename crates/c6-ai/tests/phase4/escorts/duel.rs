//! Directed landings on an open shore of the README Duel.
use super::*;
use c6_core::UnitKind;
use c6_core::{Direction, MovementPoints as Mp};
use c6_rules::{Domain, Feature, Leader};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[derive(Clone, Copy)]
struct Shore {
    sea: PlotId,
    beach: PlotId,
    inland: PlotId,
    bay: PlotId,
}

fn shore(s: &GameState) -> Shore {
    let b = s.board();
    let g = b.geometry();
    let free = |p: PlotId| {
        b.landmark(p).is_none()
            && b.improvement(p).is_none()
            && !s.units().iter().any(|(_, u)| g.distance(p, u.plot) < 3)
    };
    let water = |p| b.terrain(p) == Terrain::Coast && b.is_navigable_water(p) && free(p);
    for i in 0..b.plot_count() {
        let beach = PlotId::new(i as u32);
        if !b.is_passable_land(beach)
            || b.is_hills(beach)
            || b.feature(beach) != Feature::None
            || !free(beach)
        {
            continue;
        }
        for d in Direction::ALL {
            let Some(sea) = g.neighbor(beach, d).filter(|&p| water(p)) else {
                continue;
            };
            if b.has_cliff_edge(beach, d) {
                continue;
            }
            let Some(inland) = g
                .neighbor(beach, d.opposite())
                .filter(|&p| b.is_passable_land(p) && free(p))
            else {
                continue;
            };
            if let Some(bay) = g
                .in_radius(beach, 1)
                .skip(1)
                .map(|(p, _)| p)
                .find(|&p| p != sea && water(p))
            {
                return Shore {
                    beach,
                    sea,
                    inland,
                    bay,
                };
            }
        }
    }
    panic!("open coast")
}

fn duel<T>(setup: impl FnOnce(&mut WorldMut<'_>, Shore) -> T) -> (Simulator, Shore, T) {
    let mut s = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
    .snapshot();
    let shore = shore(&s);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.set_war(A, B, true);
    w.grant_tech(A, c6_core::TechKind::Shipbuilding);
    let data = setup(&mut w, shore);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_snapshot(s), shore, data)
}
fn view(sim: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, A).unwrap()
}
fn step(sim: &mut Simulator, unit: UnitId, to: PlotId) {
    let cmd = Command::Movement(MovementOrder::MoveUnit { unit, to });
    assert!(view(sim).can_step(unit, to));
    sim.validate(A, &cmd).unwrap();
    sim.execute(A, cmd).unwrap();
    let bytes = bincode::serialize(sim.state()).unwrap();
    *sim = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
}

#[test]
fn reverse_forecasts_use_live_embarkation_until_movement_in_both_directions() {
    for landing in [false, true] {
        let (mut sim, p, (warrior, enemy)) = duel(|w, p| {
            let settler = spawn_at(w, B, UnitKind::Settler, p.inland);
            let city = lifecycle::apply_found_city(w, B, settler, p.inland, "Chang'an".into());
            w.set_city_outer_hp(city, 100);
            w.set_city_outer_max_hp(city, 100);
            w.set_highest_ranged_strength(B, 35);
            let warrior = spawn_at(
                w,
                A,
                UnitKind::Warrior,
                if landing { p.sea } else { p.beach },
            );
            w.set_unit_embarked(warrior, landing);
            let enemy = spawn_at(w, B, UnitKind::Galley, p.bay);
            (warrior, enemy)
        });
        let to = if landing { p.beach } else { p.sea };
        let v = view(&sim);
        let counter = v.forecast_return_at(warrior, enemy, to).unwrap();
        let strike = v.projected_site_return_at(warrior, p.inland, to).unwrap();
        assert_eq!(counter.attacker_damage > 0, !landing);
        let from = v.own_unit(warrior).unwrap().plot;
        assert_eq!(
            counter.defender_strength,
            v.forecast_return_at(warrior, enemy, from)
                .unwrap()
                .defender_strength
        );
        assert_eq!(
            strike.defender_strength,
            v.projected_site_return_at(warrior, p.inland, from)
                .unwrap()
                .defender_strength
        );
        step(&mut sim, warrior, to);
        let v = view(&sim);
        assert_eq!(v.own_unit(warrior).unwrap().embarked, !landing);
        let arrived = v.forecast_return_at(warrior, enemy, to).unwrap();
        assert_eq!(arrived.attacker_damage > 0, landing);
        assert_ne!(arrived.defender_strength, counter.defender_strength);
        assert_ne!(
            v.projected_site_return_at(warrior, p.inland, to)
                .unwrap()
                .defender_strength,
            strike.defender_strength
        );
    }
}

#[test]
fn land_members_keep_their_minimum_step_when_a_partly_spent_ship_detaches() {
    let (mut sim, p, (ship, guard)) = duel(|w, p| {
        let ship = spawn_at(w, A, UnitKind::Galley, p.sea);
        let guard = spawn_at(w, A, UnitKind::Warrior, p.sea);
        w.set_unit_movement(ship, Mp::ONE);
        w.set_unit_has_moved(ship, true);
        w.set_unit_embarked(guard, true);
        w.link_escort(ship, guard);
        (ship, guard)
    });
    for id in [ship, guard] {
        let mut q = view(&sim).spatial_queries(Default::default());
        let at = q.route(id, p.beach).unwrap()[0];
        assert_eq!(
            (at.plot, at.turn, at.remaining, at.unit_remaining),
            (p.beach, 0, Mp::ZERO, (id == guard).then_some(Mp::ZERO))
        );
        assert!(q.reach(id, 1).contains(&at));
    }
    step(&mut sim, ship, p.beach);
    assert_group(&sim, &[guard]);
    assert_group(&sim, &[ship]);
    assert_eq!(view(&sim).own_unit(ship).unwrap().plot, p.sea);
    assert_eq!(view(&sim).own_unit(guard).unwrap().plot, p.beach);
}

#[test]
fn mixed_groups_use_naval_control_on_a_coastal_center_or_canal() {
    let r = stock_rules();
    for canal in [false, true] {
        let (mut sim, p, units) = duel(|w, p| {
            let site = if canal { p.inland } else { p.beach };
            let settler = spawn_at(w, A, UnitKind::Settler, site);
            let city = lifecycle::apply_found_city(w, A, settler, site, "Rome".into());
            if canal {
                let kind = r
                    .districts
                    .iter()
                    .find(|d| d.role == c6_rules::DistrictRole::Canal)
                    .unwrap()
                    .kind;
                economy::complete_item(
                    w,
                    city,
                    c6_sim::state::ProductionItem::District {
                        kind,
                        plot: p.beach,
                    },
                );
            }
            let ship = spawn_at(w, A, UnitKind::Galley, p.sea);
            let guard = spawn_at(w, A, UnitKind::Warrior, p.sea);
            w.set_unit_embarked(guard, true);
            w.link_escort(ship, guard);
            spawn_at(w, B, UnitKind::Galley, p.bay);
            [ship, guard]
        });
        for id in units {
            let plan = c6_sim::movement::prepare_step(sim.state(), A, id, p.beach).unwrap();
            assert!(plan.triggers_zoc);
            let mut q = view(&sim).spatial_queries(Default::default());
            let at = *q.route(id, p.beach).unwrap().last().unwrap();
            assert_eq!((at.plot, at.turn), (p.beach, 0));
            assert!(at.remaining.is_zero() && !at.embarked);
            // The bounded search prefers the one-step landing. A longer
            // equal-turn route can leave a different individual ship budget.
            let stop = *q.reach(id, 1).iter().find(|a| a.plot == p.beach).unwrap();
            assert_eq!(
                (
                    stop.turn,
                    stop.remaining,
                    stop.embarked,
                    stop.land_remaining
                ),
                (at.turn, at.remaining, at.embarked, at.land_remaining)
            );
            assert_eq!(q.take_path_to(id, p.beach).unwrap(), &[stop]);
        }
        step(&mut sim, units[1], p.beach);
        assert_group(&sim, &units);
        for id in units {
            let u = view(&sim).own_unit(id).unwrap();
            assert_eq!(
                (u.plot, u.embarked, u.moved_into_zoc),
                (p.beach, false, true)
            );
            assert!(!view(&sim).can_step(id, p.sea));
            assert!(
                view(&sim)
                    .spatial_queries(Default::default())
                    .in_enemy_zone_of_control(id)
            );
        }
    }
}

// The shooter must have four movement points on land as well as at sea.
fn landing_archer() -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == "scythian_horse_archer")
        .unwrap()
        .kind
}

#[test]
fn exhausted_escort_allows_an_individual_shot_but_a_parked_ship_cannot_fire_from_land() {
    let r = stock_rules();
    let naval = r
        .units
        .iter()
        .find(|d| {
            d.domain == Domain::Sea && d.supports_attack_mode(AttackMode::Ranged) && d.range >= 2
        })
        .unwrap()
        .kind;
    let (mut sim, p, (archer, ship)) = duel(|w, p| {
        let ship = spawn_at(w, A, naval, p.sea);
        let archer = spawn_at(w, A, landing_archer(), p.sea);
        let builder = spawn_at(w, A, UnitKind::Builder, p.sea);
        for (id, moves) in [(archer, 4), (builder, 3)] {
            w.set_unit_embarked(id, true);
            w.set_unit_movement(id, Mp::from_whole(moves));
            w.set_unit_movement_start(id, w.unit(id).movement);
            w.link_escort(ship, id);
        }
        spawn_at(w, B, UnitKind::Archer, p.inland);
        (archer, ship)
    });
    let mode = AttackMode::Ranged;
    let mut q = view(&sim).spatial_queries(Default::default());
    assert!(!q.attack_origins(ship, mode, p.inland, 2).contains(&p.beach));
    let at = q.route(archer, p.beach).unwrap()[0];
    assert_eq!((at.remaining, at.unit_remaining), (Mp::ZERO, Some(Mp::ONE)));
    assert!(
        q.attack_origins(archer, mode, p.inland, 1)
            .contains(&p.beach)
    );
    let cmd = Command::Combat(CombatOrder::Attack {
        attacker: archer,
        mode,
        plot: p.inland,
    });
    assert!(sim.validate(A, &cmd).is_err());
    step(&mut sim, archer, p.beach);
    assert!(view(&sim).can_attack(archer, mode, p.inland));
    assert_eq!(view(&sim).own_unit(archer).unwrap().movement, Mp::ONE);
    sim.validate(A, &cmd).unwrap();
    sim.execute(A, cmd).unwrap();
}

#[test]
fn danger_counts_a_landing_archer_only_when_the_archer_can_shoot() {
    for balance in [3, 4] {
        let (mut sim, p, archer) = duel(|w, p| {
            let archer = spawn_at(w, A, landing_archer(), p.sea);
            let builder = spawn_at(w, A, UnitKind::Builder, p.sea);
            for (id, moves) in [(archer, balance), (builder, 3)] {
                w.set_unit_embarked(id, true);
                w.set_unit_movement(id, Mp::from_whole(moves));
                w.set_unit_movement_start(id, w.unit(id).movement);
            }
            w.link_escort(archer, builder);
            spawn_at(w, B, UnitKind::Archer, p.inland);
            archer
        });
        let qin = PlayerView::from_simulator(&sim, B).unwrap();
        let mut q = qin.spatial_queries(Default::default());
        assert_eq!(q.danger()[p.inland.index()], u16::from(balance > 3));
        assert_eq!(q.next_turn_danger()[p.inland.index()], 0);
        step(&mut sim, archer, p.beach);
        assert_eq!(
            view(&sim).can_attack(archer, AttackMode::Ranged, p.inland),
            balance > 3
        );
    }
}

#[test]
fn admiral_leaves_a_mixed_escort_at_the_center_and_cannot_transfer_back_from_a_harbor() {
    let (mut sim, p, (admiral, guard, ship)) = duel(|w, p| {
        let settler = spawn_at(w, A, UnitKind::Settler, p.beach);
        let city = lifecycle::apply_found_city(w, A, settler, p.beach, "Rome".into());
        economy::complete_item(
            w,
            city,
            c6_sim::state::ProductionItem::District {
                kind: c6_core::DistrictKind::Harbor,
                plot: p.sea,
            },
        );
        let ship = spawn_at(w, A, UnitKind::Galley, p.beach);
        let guard = spawn_at(w, A, UnitKind::Warrior, p.beach);
        let admiral = spawn_at(w, A, UnitKind::GreatAdmiral, p.beach);
        w.link_escort(ship, guard);
        w.link_escort(ship, admiral);
        w.set_unit_movement(guard, Mp::ZERO);
        (admiral, guard, ship)
    });
    let transfer = |to| Command::Movement(MovementOrder::TransferToCity { unit: admiral, to });
    assert!(
        c6_sim::movement::transfer::destinations(sim.state(), view(&sim).actor(), admiral)
            .any(|p2| p2 == p.sea)
    );
    assert!(sim.validate(A, &transfer(p.bay)).is_err());
    sim.execute(A, transfer(p.sea)).unwrap();
    assert_group(&sim, &[ship, guard]);
    assert_group(&sim, &[admiral]);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .reset_unit_movement(admiral);
    let sim = Simulator::from_snapshot(s);
    assert!(sim.validate(A, &transfer(p.beach)).is_err());
    assert_eq!(
        c6_sim::movement::transfer::destinations(sim.state(), view(&sim).actor(), admiral).count(),
        0
    );
}

#[path = "transitions.rs"]
mod transitions;

#[test]
fn a_linked_ship_grants_support_only_if_it_stays_offshore() {
    let r = stock_rules();
    for center in [false, true] {
        let (mut sim, p, (unit, enemy)) = duel(|w, p| {
            w.grant_civic(A, r.flanking_civic.unwrap());
            if center {
                let settler = spawn_at(w, A, UnitKind::Settler, p.beach);
                lifecycle::apply_found_city(w, A, settler, p.beach, "Rome".into());
            }
            let ship = spawn_at(w, A, UnitKind::Galley, p.sea);
            let unit = spawn_at(w, A, UnitKind::Warrior, p.sea);
            w.set_unit_embarked(unit, true);
            w.link_escort(ship, unit);
            let enemy = spawn_at(w, B, UnitKind::Warrior, p.inland);
            (unit, enemy)
        });
        let f = view(&sim).forecast_return_at(unit, enemy, p.beach).unwrap();
        step(&mut sim, unit, p.beach);
        assert_eq!(view(&sim).own_unit(unit).unwrap().escort.is_some(), center);
        assert_eq!(f.attacker_damage, 0);
        let arrived = view(&sim).forecast_return_at(unit, enemy, p.beach).unwrap();
        assert!(arrived.attacker_damage > 0);
        assert_eq!(arrived.defender_strength, 20 + 2 * i32::from(!center));
    }
}

#[test]
fn a_parked_ship_leaves_the_live_land_balance_for_the_next_attack_node() {
    for moves in [3, 4] {
        let (mut sim, p, (unit, worker, ship, victim)) = duel(|w, p| {
            let ship = spawn_at(w, A, UnitKind::Galley, p.sea);
            let unit = spawn_at(w, A, UnitKind::Horseman, p.sea);
            let worker = spawn_at(w, A, UnitKind::Naturalist, p.sea);
            for (id, budget) in [(unit, 4), (worker, moves)] {
                w.set_unit_embarked(id, true);
                w.set_unit_movement(id, Mp::from_whole(budget));
                w.set_unit_movement_start(id, w.unit(id).movement);
                w.link_escort(ship, id);
            }
            w.set_feature(p.inland, Feature::None);
            w.set_terrain(p.inland, Terrain::Grassland, false);
            let victim = spawn_at(w, B, UnitKind::Warrior, p.inland);
            (unit, worker, ship, victim)
        });
        step(&mut sim, unit, p.beach);
        let v = view(&sim);
        assert!(v.can_attack(unit, AttackMode::Melee, p.inland));
        assert!(v.own_unit(ship).unwrap().escort.is_none());
        assert_eq!(v.own_unit(unit).unwrap().movement, Mp::ONE);
        assert_eq!(
            v.own_unit(worker).unwrap().movement,
            Mp::from_whole(moves - 3)
        );
        let river = sim.state().board().crosses_river(p.beach, p.inland);
        let deferred = moves == 3 || river;
        let mut q = v.spatial_queries(Default::default());
        assert_eq!(
            q.ordered(unit, p.inland, MovePolicy::PREVIEW).unwrap()[0].turn,
            u32::from(deferred)
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: p.inland,
            }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(victim).unwrap().hp == 100, deferred);
        if deferred {
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    mode: AttackMode::Melee,
                    plot: p.inland,
                }),
            )
            .unwrap();
        }
        assert!(sim.state().units().get(victim).unwrap().hp < 100);
        assert!(view(&sim).own_unit(worker).unwrap().movement.is_zero());
        assert!(!view(&sim).own_unit(ship).unwrap().movement.is_zero());
    }
}

#[path = "duel/crossings.rs"]
mod crossings;
