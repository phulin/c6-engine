//! Late Atomic checkpoints on the default Trajan/Qin map.
use super::*;
use c6_core::{DistrictKind, ResourceKind, UnitKind};
use c6_rules::{Device, WeaponProject};
use c6_sim::combat::weapons::{Launcher, Strike, forecast};
use c6_sim::state::diplomacy::WarCause;

pub(super) fn arm(w: &mut WorldMut<'_>, target: PlotId) {
    w.edit_arsenal(A, |a| a.weapons = [2, 1]);
    w.update_player_sight(A, |p, _, _| {
        p.discovered.insert(target.index());
    });
}

fn launch(sim: &mut Simulator, strike: Strike, stopped: bool) {
    let report = sim.execute(A, Command::Launch(strike)).unwrap();
    assert!(report.events.iter().any(
        |e| matches!(e, GameEvent::DeviceLaunched { intercepted, .. } if *intercepted == stopped)
    ));
}

pub(super) fn fund(sim: &Simulator, city: CityId, item: ProductionItem) -> Simulator {
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let cost = w.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(economy::credit_production(&mut w, city, cost), Some(item));
    checkpoint(&Simulator::from_snapshot(s))
}

#[test]
fn programs_devices_and_the_second_strike_budget_survive_production_checkpoints() {
    let r = stock_rules();
    let (mut sim, city) = duel(|w, rome, _| {
        let mut p = w.player_mut(A).unwrap();
        for project in r.projects.iter().filter(|p| p.weapon.is_some()) {
            p.insert_tech(project.prereq_tech.unwrap());
        }
        p.strategic_stock_mut()[ResourceKind::Uranium.index()] = 30;
        rome
    });
    let budget = |sim: &Simulator| economy::treasury::gold_budget(r, sim.state(), A).maintenance;
    let initial = budget(&sim);
    let project = |weapon| {
        ProductionItem::Project(
            r.projects
                .iter()
                .find(|p| p.weapon == Some(weapon))
                .unwrap()
                .kind,
        )
    };
    let order = |item| Command::City(CityOrder::SetProduction { city, item });
    use Device::{Nuclear, Thermonuclear};
    use WeaponProject::{Produce, Unlock};
    assert!(
        sim.validate(A, &order(project(Unlock(Thermonuclear))))
            .is_err()
    );
    for (device, amount, cost, upkeep) in [
        (Nuclear, 10, 80000, 1400),
        (Thermonuclear, 20, 100000, 3000),
    ] {
        let program = project(Unlock(device));
        let device_item = project(Produce(device, ResourceKind::Uranium));
        assert!(sim.validate(A, &order(device_item)).is_err());
        sim.execute(A, order(program)).unwrap();
        assert_eq!(
            sim.state().cities().get(city).unwrap().queue[0].cost,
            100000
        );
        sim = fund(&sim, city, program);
        assert!(sim.validate(A, &order(program)).is_err());
        let stock = view(&sim).player().strategic_amount(ResourceKind::Uranium);
        sim.execute(A, order(device_item)).unwrap();
        sim = checkpoint(&sim);
        assert_eq!(sim.state().cities().get(city).unwrap().queue[0].cost, cost);
        assert_eq!(
            view(&sim).available_strategic_resource(ResourceKind::Uranium),
            stock - amount
        );
        sim = fund(&sim, city, device_item);
        assert_eq!(
            view(&sim).player().strategic_amount(ResourceKind::Uranium),
            stock - amount
        );
        assert_eq!(budget(&sim) - initial, upkeep);
    }
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "second_strike_capability")
        .unwrap()
        .kind;
    s.world_mut(&mut context)
        .player_mut(A)
        .unwrap()
        .active_policies_mut()
        .push(card);
    assert_eq!(budget(&Simulator::from_snapshot(s)) - initial, 1500);
}

#[test]
fn pillaged_center_evacuates_a_surviving_patrol_and_needs_cleanup_then_repair() {
    let r = stock_rules();
    let (mut sim, (city, patrol, carrier, strike)) = duel(|w, rome, qin| {
        let target = w.state().cities().get(qin).unwrap().plot;
        let staging = strip_site(w.state(), target, 4, 8);
        let b = w.state().board();
        let port = b
            .geometry()
            .in_radius(target, 15)
            .find(|&(p, d)| d > 2 && b.is_navigable_water(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let deployed = b
            .geometry()
            .in_radius(target, 6)
            .find(|&(p, d)| {
                d >= 3 && p != staging && p != port && b.owner(p).is_none() && b.is_passable_land(p)
            })
            .unwrap()
            .0;
        let carrier = spawn_at(w, B, UnitKind::AircraftCarrier, port);
        let patrol = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        w.patrol(patrol, Some(deployed));
        let base = strip(w, A, staging);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        arm(w, target);
        strips::open_turn(w, rome);
        (
            qin,
            patrol,
            carrier,
            Strike {
                device: Device::Thermonuclear,
                launcher: Launcher::Unit(bomber),
                target,
            },
        )
    });
    launch(&mut sim, strike, false);
    let target = strike.target;
    let center = sim.state().board().district(target).unwrap();
    assert_eq!(sim.state().fallout(target), 20);
    assert!(sim.state().flight(patrol).unwrap().patrol.is_some());
    assert!(sim.state().diplomacy().get(A, B).weariness > 0);
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(A, Command::EndTurn).unwrap();
        let s = game.state();
        assert_eq!(s.flight(patrol).unwrap().base, Base::Carrier(carrier));
        assert!(available_base(r, s, B, Base::Center(city)).is_none());
        assert!(economy::can_produce(r, s, city, ProductionItem::Unit(UnitKind::Builder)).is_ok());
        assert!(economy::can_produce(r, s, city, ProductionItem::Unit(UnitKind::Trader)).is_err());
        assert!(economy::can_produce(r, s, city, ProductionItem::RepairDistrict(center)).is_err());
    }
    assert!(sim.state() == replay.state());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let builder = spawn_at(&mut w, B, UnitKind::Builder, target);
    c6_sim::visibility::refresh_all(&mut w);
    let mut game = checkpoint(&Simulator::from_snapshot(state));
    game.execute(
        B,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::CleanFallout,
        }),
    )
    .unwrap();
    assert_eq!(game.state().fallout(target), 0);
    assert!(
        economy::can_produce(
            r,
            game.state(),
            city,
            ProductionItem::Unit(UnitKind::Builder)
        )
        .is_err()
    );
    let item = ProductionItem::RepairDistrict(center);
    game.execute(B, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let game = fund(&game, city, item);
    assert_eq!(
        available_base(r, game.state(), B, Base::Center(city)),
        Some(target)
    );
    assert!(
        economy::can_produce(
            r,
            game.state(),
            city,
            ProductionItem::Unit(UnitKind::Builder)
        )
        .is_ok()
    );
}

#[test]
fn missile_bypasses_deployed_interceptor_but_sinking_its_carrier_removes_the_patrol() {
    let r = stock_rules();
    let (mut sim, (strike, ship, fighter, patrol, sub)) = duel(|w, _, qin| {
        w.end_war(A, B, false);
        let b = w.state().board();
        let origin = w.state().cities().get(qin).unwrap().plot;
        let target = b
            .geometry()
            .in_radius(origin, 15)
            .find(|&(p, _)| b.is_navigable_water(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let start = b
            .geometry()
            .in_radius(target, 12)
            .find(|&(p, d)| d >= 3 && b.is_navigable_water(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let patrol = b
            .geometry()
            .in_radius(target, 6)
            .find(|&(p, d)| d >= 3 && p != start && b.is_passable_land(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let ship = spawn_at(w, B, UnitKind::AircraftCarrier, target);
        let fighter = plane(w, B, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(fighter, Some(patrol));
        let kind = r
            .units
            .iter()
            .find(|d| d.flags.wmd_capable && d.domain == c6_rules::Domain::Sea)
            .unwrap()
            .kind;
        let sub = spawn_at(w, A, kind, start);
        arm(w, target);
        (
            Strike {
                device: Device::Nuclear,
                launcher: Launcher::Unit(sub),
                target,
            },
            ship,
            fighter,
            patrol,
            sub,
        )
    });
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        assert_eq!(forecast(game.world(), A, strike).unwrap().damage, 0);
        launch(game, strike, false);
        assert_eq!(game.state().fallout(patrol), 0);
        for unit in [ship, fighter] {
            assert!(game.state().units().get(unit).is_none());
        }
        assert!(game.runtime().units_at(patrol).all(|id| id != fighter));
        assert_eq!(game.state().units().get(sub).unwrap().hp, 100);
        assert_eq!(
            game.state().diplomacy().war_cause(A, B),
            Some(WarCause::Surprise)
        );
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn battery_stops_silo_and_supports_the_patrol_against_a_bomber_before_war() {
    let r = stock_rules();
    let (sim, (silo, bomber, patrol, battery)) = duel(|w, rome, _| {
        w.end_war(A, B, false);
        let c = w.state().cities().get(rome).unwrap();
        let site = c
            .territory
            .iter()
            .copied()
            .find(|&p| p != c.plot && w.state().board().is_passable_land(p))
            .unwrap();
        let target = strip_site(w.state(), c.plot, 4, 8);
        let field = strip_site(w.state(), target, 3, 6);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Center(rome));
        w.edit_unit(bomber, |u| u.hp = 50);
        let base = strip(w, B, field);
        let patrol = plane(w, B, UnitKind::Fighter, base);
        w.patrol(patrol, Some(target));
        let sam = r.units.iter().find(|u| u.key == "mobile_sam").unwrap().kind;
        let battery = spawn_at(w, B, sam, target);
        w.set_improvement(site, c6_core::ImprovementKind::MissileSilo);
        arm(w, target);
        (
            Strike {
                device: Device::Nuclear,
                launcher: Launcher::Silo(site),
                target,
            },
            bomber,
            patrol,
            battery,
        )
    });
    for strike in [
        silo,
        Strike {
            launcher: Launcher::Unit(bomber),
            ..silo
        },
    ] {
        let mut game = checkpoint(&sim);
        let preview = forecast(game.world(), A, strike).unwrap();
        assert!(preview.intercepted);
        launch(&mut game, strike, true);
        let s = game.state();
        assert!(!s.has_fallout() && !s.is_at_war(A, B));
        assert_eq!(s.players().get(A).unwrap().arsenal.weapons, [1, 1]);
        assert_eq!(s.units().get(battery).unwrap().hp, 100);
        let air = strike != silo;
        assert_eq!(s.units().get(patrol).unwrap().hp < 100, air);
        assert_eq!(s.flight(patrol).unwrap().last_intercept.is_some(), air);
        assert_eq!(s.units().get(bomber).is_none(), air);
    }
}

#[test]
fn forced_carrier_placement_moves_deck_aircraft_independently_until_the_next_step() {
    let (mut sim, (ship, bomber, fighter, west, patrol)) = duel(|w, _, qin| {
        w.end_war(A, B, false);
        let b = w.state().board();
        let g = b.geometry();
        let origin = w.state().cities().get(qin).unwrap().plot;
        let (start, west, patrol) = g
            .neighborhood(origin, 18)
            .find_map(|p| {
                let west = g.neighbor(p, c6_core::Direction::West)?;
                let east = g.neighbor(p, c6_core::Direction::East)?;
                if ![p, west, east]
                    .into_iter()
                    .all(|q| b.is_navigable_water(q) && b.owner(q).is_none())
                {
                    return None;
                }
                let patrol = g
                    .in_radius(p, 5)
                    .find(|&(q, d)| d >= 3 && b.owner(q).is_none() && b.is_navigable_water(q))?
                    .0;
                Some((p, west, patrol))
            })
            .unwrap();
        w.transfer_territory(qin, start);
        spawn_at(w, A, UnitKind::AircraftCarrier, west);
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, start);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(ship));
        let fighter = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(fighter, Some(patrol));
        (ship, bomber, fighter, west, patrol)
    });
    sim.execute(
        A,
        Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    let s = sim.state();
    let at = s.units().get(ship).unwrap().plot;
    assert_ne!(s.board().owner(at), Some(B));
    assert_ne!(at, west);
    assert_eq!(s.units().get(bomber).unwrap().plot, west);
    assert_eq!(s.flight(bomber).unwrap().base, Base::Carrier(ship));
    assert_eq!(s.flight(bomber).unwrap().patrol, None);
    assert_eq!(s.flight(fighter).unwrap().patrol, Some(patrol));
    let next = s
        .board()
        .geometry()
        .neighborhood(at, 1)
        .find(|&q| {
            q != at
                && q != west
                && q != patrol
                && s.board().is_navigable_water(q)
                && sim.validate(A, &step(ship, q)).is_ok()
        })
        .unwrap();
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(A, step(ship, next)).unwrap();
        assert_eq!(game.state().units().get(bomber).unwrap().plot, next);
        assert_eq!(game.state().flight(fighter).unwrap().patrol, Some(patrol));
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn repeat_blast_counts_contaminated_jobs_but_cannot_remove_the_entire_population() {
    let r = stock_rules();
    let (mut sim, (strikes, city, worked)) = duel(|w, _, qin| {
        let c = w.state().cities().get(qin).unwrap();
        let target = c.plot;
        let worked = economy::citizens::managed_plots(r, w.state(), B, qin)
            .unwrap()
            .into_iter()
            .find(|job| job.capacity > 0)
            .unwrap()
            .plot;
        let staging = strip_site(w.state(), target, 3, 6);
        let base = strip(w, A, staging);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        let second = plane(w, A, UnitKind::Bomber, base);
        arm(w, target);
        w.set_fallout(worked, 15);
        w.edit_city(qin, |c| {
            c.population = 4;
            c.worked_plots = vec![worked];
            c.locked_plots = vec![worked];
        });
        (
            [bomber, second].map(|unit| Strike {
                device: Device::Nuclear,
                launcher: Launcher::Unit(unit),
                target,
            }),
            qin,
            worked,
        )
    });
    // Reassignment after the first blast fills three jobs, all within
    // the blast radius. ChangePopulation rejects the entire second loss.
    for (workers, strike) in [1, 3].into_iter().zip(strikes) {
        sim = checkpoint(&sim);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.worked_plots.len(), workers);
        assert!(
            c.worked_plots.iter().all(|&p| sim
                .state()
                .board()
                .geometry()
                .distance(strike.target, p)
                <= 1)
        );
        launch(&mut sim, strike, false);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.population, 3);
        assert!(c.worked_plots.contains(&worked));
        assert_eq!(sim.state().fallout(worked), 15);
    }
}

#[test]
fn remote_encampment_keeps_training_available_until_both_sites_are_hit() {
    let r = stock_rules();
    let (mut game, (strike, city)) = duel(|w, _, qin| {
        let target = w.state().cities().get(qin).unwrap().plot;
        let camp = strip_site(w.state(), target, 2, 3);
        let staging = strip_site(w.state(), target, 4, 7);
        w.transfer_territory(qin, camp);
        economy::complete_item(
            w,
            qin,
            ProductionItem::District {
                kind: DistrictKind::Encampment,
                plot: camp,
            },
        );
        let oil = r.unit(UnitKind::Infantry).prereq_resource.unwrap();
        w.player_mut(B).unwrap().strategic_stock_mut()[oil.index()] = 10;
        let base = strip(w, A, staging);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        arm(w, target);
        arm(w, camp);
        (
            Strike {
                device: Device::Nuclear,
                launcher: Launcher::Unit(bomber),
                target,
            },
            qin,
        )
    });
    let train = |sim: &Simulator| {
        economy::can_produce(
            r,
            sim.state(),
            city,
            ProductionItem::Unit(UnitKind::Infantry),
        )
    };
    train(&game).unwrap();
    launch(&mut game, strike, false);
    game = checkpoint(&game);
    train(&game).unwrap();
    let camp = game
        .state()
        .cities()
        .get(city)
        .unwrap()
        .districts
        .iter()
        .filter_map(|&id| game.state().districts().get(id))
        .find(|d| d.kind == DistrictKind::Encampment)
        .unwrap()
        .plot;
    let held = Strike {
        target: camp,
        ..strike
    };
    let report = game.execute(A, Command::Launch(held)).unwrap();
    assert!(
        !report
            .events
            .iter()
            .any(|e| matches!(e, GameEvent::DeviceLaunched { .. }))
    );
    train(&game).unwrap();
    game = checkpoint(&game);
    missions::pass_to(&mut game, A);
    assert_eq!(train(&game), Err("training district unavailable"));
}

#[path = "nuclear/aftermath.rs"]
mod aftermath;
