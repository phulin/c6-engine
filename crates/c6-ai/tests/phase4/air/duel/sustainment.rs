//! Late operations across the world-turn exposure and player upkeep passes.
use super::*;
use c6_core::{ResourceKind, UnitKind};
use c6_sim::BuilderAction;
use c6_sim::state::climate::{Consumption, Fuel, Lowland};

fn builder_action(builder: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction { builder, action })
}

fn resume(mut s: GameState) -> Simulator {
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    c6_sim::visibility::refresh_all(&mut w);
    checkpoint(&Simulator::from_snapshot(s))
}

#[test]
fn a_blast_erases_hangar_credit_but_preserves_the_interrupted_runway_repair() {
    let r = stock_rules();
    let hangar = r.buildings.iter().find(|b| b.key == "hangar").unwrap().kind;
    let (mut sim, (city, field, bomb, patrol, deck)) = duel(|w, _, qin| {
        let base = pairing::field(w, qin);
        let Base::Aerodrome(field) = base else {
            unreachable!()
        };
        let target = base.plot(w.state()).unwrap();
        w.add_city_building(qin, hangar);
        let patrol = plane(w, B, UnitKind::Fighter, base);
        let deck = pairing::deck(w, target);
        let staging = strip_site(w.state(), target, 4, 8);
        let from = strip(w, A, staging);
        let bomber = plane(w, A, UnitKind::Bomber, from);
        let sector = strip_site(w.state(), target, 3, 4);
        w.patrol(patrol, Some(sector));
        w.set_district_pillaged(field, true);
        w.pillage_building(qin, hangar);
        let item = ProductionItem::RepairDistrict(field);
        let cost = economy::city_production_cost_hundredths(
            r,
            w.state(),
            w.state().cities().get(qin).unwrap(),
            item,
        );
        w.append_city_order(
            qin,
            c6_sim::state::ProductionOrder {
                item,
                cost,
                progress: 1250,
                fraction: 32,
            },
        );
        nuclear::arm(w, target);
        (
            qin,
            field,
            Strike {
                device: Device::Nuclear,
                launcher: Launcher::Unit(bomber),
                target,
            },
            patrol,
            deck,
        )
    });
    issue(&mut sim, Command::Launch(bomb));
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    pass_to(&mut sim, B);
    assert_eq!(sim.state().flight(patrol).unwrap().base, deck);
    let repair = |item| {
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        })
    };
    let runway = ProductionItem::RepairDistrict(field);
    assert!(sim.validate(B, &repair(runway)).is_err());
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let builder = spawn_at(
        &mut s.world_mut(&mut context),
        B,
        UnitKind::Builder,
        bomb.target,
    );
    sim = resume(s);
    issue(
        &mut sim,
        builder_action(builder, BuilderAction::CleanFallout),
    );
    issue(&mut sim, repair(runway));
    let front = sim.state().cities().get(city).unwrap().queue[0];
    assert_eq!((front.progress, front.fraction), (1250, 32));
    sim = nuclear::fund(&sim, city, runway);
    let item = ProductionItem::RepairBuilding(hangar);
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(v.aerodrome_capacity(city), Some((0, 3)));
    assert_eq!(v.production_cost(city, item), Some(38000));
    issue(&mut sim, repair(item));
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0].cost, 38000);
    sim = nuclear::fund(&sim, city, item);
    issue(
        &mut sim,
        Command::Air(Order::Rebase {
            unit: patrol,
            base: Base::Aerodrome(field),
        }),
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .aerodrome_capacity(city),
        Some((1, 4))
    );
    let mut s = sim.snapshot();
    s.world_mut(&mut context).pillage_building(city, hangar);
    let sim = resume(s);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .production_cost(city, item),
        Some(9500)
    );
}

#[test]
fn repaired_aluminum_changes_next_mission_only_after_collection_and_payment() {
    let r = stock_rules();
    let (mut sim, (builder, bomber, interceptor, target)) = duel(|w, rome, _| {
        let c = w.state().cities().get(rome).unwrap();
        let mine = c
            .territory
            .iter()
            .copied()
            .find(|&p| p != c.plot && w.state().board().is_passable_land(p))
            .unwrap();
        w.set_resource(mine, ResourceKind::Aluminum);
        w.set_improvement(mine, c6_core::ImprovementKind::Mine);
        w.damage_improvement(mine);
        let builder = spawn_at(w, A, UnitKind::Builder, mine);
        let (deck, target, _) = fleet::offshore(w.state(), rome);
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(ship));
        let p = strip_site(w.state(), target, 3, 6);
        let strip = strip(w, B, p);
        let interceptor = plane(w, B, UnitKind::Fighter, strip);
        w.patrol(interceptor, Some(target));
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Aluminum.index()) as u16),
                0,
            )
        };
        economy::power::settle(w, A);
        (builder, bomber, interceptor, target)
    });
    let forecast = |sim: &Simulator| {
        c6_sim::combat::air::forecast(sim.world(), view(sim).actor(), bomber, target).unwrap()
    };
    let f = forecast(&sim);
    assert_eq!(f.combat.attacker_strength, 65);
    assert_eq!(f.from_interceptor, combat::compute_damage(100, 65, 6, 100));
    issue(
        &mut sim,
        builder_action(builder, BuilderAction::RepairImprovement),
    );
    assert_eq!(forecast(&sim), f);
    pass_to(&mut sim, A);
    let f = forecast(&sim);
    assert_eq!(f.combat.attacker_strength, 85);
    assert_eq!(f.from_interceptor, combat::compute_damage(100, 85, 6, 100));
    assert_eq!(
        view(&sim).available_strategic_resource(ResourceKind::Aluminum),
        r.resource(ResourceKind::Aluminum).extraction - 1
    );
    let mut rng = sim.state().rng().gameplay;
    let loss = combat::compute_damage(100, 85, rng.below(12) as i32, 100);
    let counter = combat::compute_damage(85, 100, rng.below(12) as i32, 100);
    issue(&mut sim, strike(bomber, target, AttackMode::Bombard));
    assert_eq!(sim.state().rng().gameplay, rng);
    for (id, n) in [(bomber, loss), (interceptor, counter)] {
        assert_eq!(sim.state().units().get(id).unwrap().hp, 100 - n as i16);
    }
}

#[test]
fn zero_modified_anti_air_still_draws_a_primary_strike_and_retaliation() {
    let r = stock_rules();
    let (mut sim, (bomber, target, ship)) = duel(|w, rome, _| {
        let (deck, target, _) = fleet::offshore(w.state(), rome);
        let carrier = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(carrier));
        let battleship = r.units.iter().find(|u| u.key == "battleship").unwrap().kind;
        let ship = spawn_at(w, B, battleship, target);
        let reserve = fleet::offshore(w.state(), rome).0;
        spawn_at(w, B, UnitKind::Ironclad, reserve);
        // Two consumers and seven units of overreservation give a 450% deficit.
        {
            w.change_reserved_resource(B, ResourceKind::Coal, 7)
        };
        economy::power::settle(w, B);
        (bomber, target, ship)
    });
    assert_eq!(sim.state().units().get(ship).unwrap().fuel_penalty, 90);
    let f = c6_sim::combat::air::forecast(sim.world(), view(&sim).actor(), bomber, target).unwrap();
    assert_eq!(f.combat.defender_strength, 0);
    assert_eq!(
        (f.combat.defender_damage, f.combat.attacker_damage),
        (100, 1)
    );
    let mut rng = sim.state().rng().gameplay;
    rng.below(12);
    rng.below(12);
    issue(&mut sim, strike(bomber, target, AttackMode::Bombard));
    assert_eq!(sim.state().rng().gameplay, rng);
    assert!(sim.state().units().get(ship).is_none());
    assert_eq!(view(&sim).own_unit(bomber).unwrap().hp, 99);
}

#[test]
fn rising_water_evacuates_the_patrol_and_removes_the_field_on_a_later_round() {
    let r = stock_rules();
    let (mut sim, (city, base, fighter, site)) = duel(|w, rome, _| {
        let base = pairing::field(w, rome);
        let site = base.plot(w.state()).unwrap();
        w.set_lowland(site, Lowland::OneMeter);
        let fighter = plane(w, A, UnitKind::Fighter, base);
        let sector = strip_site(w.state(), site, 3, 4);
        w.patrol(fighter, Some(sector));
        {
            w.set_climate_phase(1);
            w.add_carbon_fuel(
                A,
                Fuel {
                    resource: ResourceKind::Coal,
                    total: Consumption {
                        raw_q8: 256000,
                        weighted_q8: 256000,
                    },
                    turn: Default::default(),
                },
            );
        };
        (rome, base, fighter, site)
    });
    pass_to(&mut sim, A);
    assert!(sim.state().board().is_flooded(site));
    assert_eq!(
        view(&sim)
            .own_unit(fighter)
            .and_then(|_| sim.state().flight(fighter))
            .unwrap()
            .base,
        Base::Center(city)
    );
    assert_eq!(
        view(&sim)
            .own_unit(fighter)
            .and_then(|_| sim.state().flight(fighter))
            .unwrap()
            .patrol,
        None
    );
    assert!(available_base(r, sim.state(), A, base).is_none());
    let Base::Aerodrome(id) = base else {
        unreachable!()
    };
    assert!(
        view(&sim)
            .production_cost(city, ProductionItem::RepairDistrict(id))
            .is_none()
    );
    for _ in 0..2 {
        pass_to(&mut sim, A);
    }
    assert!(sim.state().board().is_submerged(site));
    assert!(sim.state().districts().get(id).is_none());
    assert_eq!(
        view(&sim)
            .own_unit(fighter)
            .and_then(|_| sim.state().flight(fighter))
            .unwrap()
            .base,
        Base::Center(city)
    );
}

#[test]
fn fallout_kills_the_carrier_and_both_flights_but_only_earlier_slots_still_consume_fuel() {
    let (mut sim, (ship, deck, patrol, survivor)) = duel(|w, rome, _| {
        let (port, sector, _) = fleet::offshore(w.state(), rome);
        let deck = spawn_at(w, A, UnitKind::Bomber, port);
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, port);
        w.base_aircraft(deck, Base::Carrier(ship));
        let patrol = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(patrol, Some(sector));
        let survivor = plane(w, A, UnitKind::Fighter, Base::Center(rome));
        w.set_unit_hp(ship, 50);
        w.set_fallout(port, 3);
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Aluminum.index()) as u16),
                1,
            )
        };
        (ship, deck, patrol, survivor)
    });
    pass_to(&mut sim, A);
    for id in [ship, deck, patrol] {
        assert!(sim.state().units().get(id).is_none());
        assert!(sim.state().flight(id).is_none());
    }
    assert_eq!(view(&sim).own_unit(survivor).unwrap().fuel_penalty, 10);
    pass_to(&mut sim, A);
    assert_eq!(view(&sim).own_unit(survivor).unwrap().fuel_penalty, 20);
}
