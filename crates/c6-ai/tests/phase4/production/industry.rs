use super::*;
use c6_core::{BuildingKind, ResourceKind, UnitKind};
use c6_rules::{Era, Leader, MilitaryFormation};
use c6_sim::state::air::Base;

fn resume(s: &GameState) -> Simulator {
    let checkpoint = bincode::serialize(s).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&checkpoint).unwrap())
}

#[test]
fn duel_modern_renewable_surplus_survives_checkpoint_and_new_load_is_counted_once() {
    let r = stock_rules();
    let mut state = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(310);
    w.set_world_era(Era::Modern);
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind;
    for actor in [A, B] {
        let settler = w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let site = w.state().units().get(settler).unwrap().plot;
        let city = lifecycle::apply_found_city(&mut w, actor, settler, site, "Capital".into());
        let panel = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&p| {
                p != site
                    && !w
                        .state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .worked_plots
                        .contains(&p)
            })
            .unwrap();
        w.set_terrain(panel, Terrain::Grassland, false);
        w.set_improvement(panel, solar);
        economy::power::settle(&mut w, actor);
        // Compare with the same capital in a blackout, keeping any
        // player-specific yield multipliers in both projections.
        w.set_improvement_pillaged(panel, true);
        let dark_factory = economy::building_output(r, w.state(), city, BuildingKind::Factory)
            .unwrap()
            .production;
        let dark_lab = economy::building_output(r, w.state(), city, BuildingKind::ResearchLab)
            .unwrap()
            .science;
        w.set_improvement_pillaged(panel, false);
        let sim = resume(w.state());
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        let output = |k| view.building_output(city, k).unwrap();
        assert_eq!(
            c6_sim::economy::stockpile::capacity(sim.rules(), sim.state(), view.player()),
            50
        );
        // Isolate the raw building yields with the same power supply.
        // Without the Prince AI bonus, power exactly doubles production.
        let mut control = sim.snapshot();
        let mut control_log = c6_sim::SimRuntime::setup();
        let mut neutral = control.world_mut(&mut control_log);
        neutral.edit_player(actor, |player| {
            player.set_human_difficulty(Some(c6_rules::Difficulty::Prince))
        });
        let factory = |s: &GameState| {
            economy::building_output(r, s, city, BuildingKind::Factory)
                .unwrap()
                .production
        };
        let raw_powered = factory(neutral.state());
        neutral.set_improvement_pillaged(panel, true);
        let raw_dark = factory(neutral.state());
        assert_eq!(raw_dark, 300);
        assert_eq!(raw_powered, 2 * raw_dark);

        // The stock Prince computer bonus applies once to the full Q8
        // output. Verify each prediction against the unmodified control.
        let player = w.state().players().get(actor).unwrap();
        assert_eq!(
            player.computer_difficulty(),
            Some(c6_rules::Difficulty::Prince)
        );
        let city_rate = |whole: i32| {
            let ticks = whole * 256;
            (ticks + ticks * 20 / 100) * 100 / 256
        };
        assert_eq!(dark_factory, city_rate(raw_dark / 100));
        assert_eq!(
            output(BuildingKind::Factory).production,
            city_rate(raw_powered / 100)
        );
        assert_eq!(output(BuildingKind::ResearchLab).science, dark_lab);
        w.add_city_building(city, BuildingKind::Factory);
        assert!(w.state().cities().get(city).unwrap().fully_powered(r));
        let powered = economy::city_yields(r, w.state(), city);
        w.set_improvement_pillaged(panel, true);
        let dark = economy::city_yields(r, w.state(), city);
        // City totals apply the percentage to the full Q8 base before
        // conversion. Two independently displayed totals can differ by
        // one hundredth from the isolated building contribution.
        neutral.add_city_building(city, BuildingKind::Factory);
        let raw_city = economy::city_yields(r, neutral.state(), city).production;
        assert_eq!(raw_city % 100, 0);
        let unpowered_base = raw_city / 100;
        assert_eq!(dark.production, city_rate(unpowered_base));
        assert_eq!(powered.production, city_rate(unpowered_base + 3));
        w.set_improvement_pillaged(panel, false);
        assert_eq!(powered, economy::city_yields(r, w.state(), city));
        let restored = resume(w.state());
        assert_eq!(
            PlayerView::from_simulator(&restored, actor)
                .unwrap()
                .building_output(city, BuildingKind::Factory)
                .unwrap()
                .production,
            city_rate(raw_powered / 100)
        );
    }
}

#[test]
fn signed_overreservation_restores_the_hold_and_stamps_the_full_deficit_until_repaid() {
    let r = stock_rules();
    let (sim, flight) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        let flight = spawn(w, A, UnitKind::Fighter, 2);
        w.base_aircraft(flight, Base::Center(city));
        w.edit_unit(flight, |u| u.hp = 70);
        w.edit_player(A, |p| {
            p.change_reserved_resource(ResourceKind::Aluminum, 30);
            p.strategic_stock[ResourceKind::Aluminum.index()] = 10;
            p.set_gold(100000);
        });
        let next = r.unit(UnitKind::Fighter).upgrade_to.unwrap();
        w.edit_player_facts(A, |p| {
            p.techs.insert(r.unit(next).prereq_tech.unwrap().index());
        });
        flight
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    assert!(economy::actions::prepare_upgrade(r, &s, A, flight).is_err());
    economy::power::settle(&mut s.world_with_rules(r, &mut context), A);
    let sim = resume(&s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.available_strategic_resource(ResourceKind::Aluminum), 0);
    assert_eq!(view.own_unit(flight).unwrap().fuel_penalty, 420);
    assert_eq!(s.climate().unit_emissions, 0);
    assert!(!c6_sim::movement::orders::can_rest_repair(
        sim.world(),
        A,
        flight
    ));
    assert_eq!(
        economy::actions::prepare_upgrade(r, &s, A, flight)
            .unwrap()
            .resource,
        None
    );
    let mut w = s.world_mut(&mut context);
    w.edit_player(A, |player| {
        player.change_reserved_resource(ResourceKind::Aluminum, -30)
    });
    economy::power::settle(&mut w, A);
    let restored = resume(w.state());
    let view = PlayerView::from_simulator(&restored, A).unwrap();
    assert!(c6_sim::movement::orders::can_rest_repair(
        restored.world(),
        A,
        flight
    ));
    assert_eq!(view.own_unit(flight).unwrap().fuel_penalty, 0);
    assert_eq!(
        view.available_strategic_resource(ResourceKind::Aluminum),
        29
    );
}

#[test]
fn bankruptcy_rescans_independent_cargo_and_promotion_records_after_each_loss() {
    let r = stock_rules();
    for cargo_first in [false, true] {
        let (sim, (_carrier, _air, army)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            w.set_terrain(plot(3), Terrain::Coast, false);
            let carrier = spawn(w, A, UnitKind::AircraftCarrier, 3);
            let air = spawn(w, A, UnitKind::Fighter, 3);
            w.base_aircraft(air, Base::Carrier(carrier));
            let army = spawn(w, A, UnitKind::Archer, 4);
            w.edit_unit(army, |u| u.formation = MilitaryFormation::Army);
            w.edit_unit(air, |u| {
                u.promotions.insert(0);
            });
            if cargo_first {
                w.edit_unit(carrier, |u| {
                    u.promotions.insert(0);
                });
            }
            w.edit_player(A, |player| player.set_gold(0));
            (carrier, air, army)
        });
        let mut state = resume(sim.state()).snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        assert_eq!(
            economy::treasury::upkeep(r, w.state().units().get(army).unwrap(), 1),
            1
        );
        // The first pass has a discount. The archer's base maintenance
        // is too low to select it even though an army still costs gold.
        economy::treasury::settle(&mut w, A, -1901, 1);

        assert!(w.state().units().get(army).is_some());
        assert!(w.state().flights().is_empty());
        assert_eq!(w.state().players().get(A).unwrap().bankruptcy_amenities, 3);
    }
}

#[test]
fn regional_factory_uses_live_host_generation_and_only_delivered_temporary_power() {
    let r = stock_rules();
    let (sim, (home, near)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let near = found(w, A, 8);
        found(w, B, 17);
        economy::complete_item(
            w,
            home,
            District {
                kind: c6_core::DistrictKind::IndustrialZone,
                plot: plot(3),
            },
        );
        w.add_city_building(home, BuildingKind::CoalPowerPlant);
        w.add_city_building(home, BuildingKind::Factory);
        // The fuel debit redistributes actual copies before delivery.
        w.edit_player(A, |player| {
            player.free_luxuries.push((ResourceKind::Toys, 1))
        });
        w.edit_player(A, |player| {
            player.strategic_stock[ResourceKind::Coal.index()] = 1
        });
        economy::power::settle(w, A);
        (home, near)
    });
    let mut state = resume(sim.state()).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let output = |s: &GameState| economy::city_yields(r, s, near).production;
    let powered = output(w.state());
    assert_eq!(w.state().cities().get(home).unwrap().temporary_power(), 2);
    w.add_city_building(home, BuildingKind::ResearchLab);
    assert_eq!(output(w.state()), powered - 300);
    w.pillage_building(home, BuildingKind::ResearchLab);
    assert_eq!(output(w.state()), powered);
    economy::power::settle(&mut w, A);
    assert_eq!(output(w.state()), powered - 300);
}

#[test]
fn an_exempt_unit_keeps_the_stamped_penalty_until_its_fuel_is_charged_again() {
    let (sim, (regular, exempt)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let regular = spawn(w, A, UnitKind::Infantry, 3);
        let exempt = spawn(w, A, UnitKind::Infantry, 4);
        w.edit_unit(regular, |u| u.formation = MilitaryFormation::Army);
        w.edit_unit_grants(exempt, |g| g.ignore_resource_maintenance = true);
        (regular, exempt)
    });
    let strength = |sim: &Simulator| {
        c6_sim::combat::evaluate_unit_strength(
            sim.world(),
            exempt,
            true,
            AttackMode::Melee,
            None,
            plot(4),
            plot(5),
        )
    };
    let healthy = strength(&sim);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_player(A, |player| {
        player.change_reserved_resource(ResourceKind::Oil, 2)
    });
    economy::power::settle(&mut w, A);
    assert_eq!(strength(&resume(w.state())), healthy - 60);
    w.remove_unit(regular);
    w.edit_player(A, |player| {
        player.change_reserved_resource(ResourceKind::Oil, -2)
    });
    economy::power::settle(&mut w, A);
    assert_eq!(strength(&resume(w.state())), healthy - 60);
    spawn(&mut w, A, UnitKind::Infantry, 3);
    economy::power::settle(&mut w, A);
    assert_eq!(strength(&resume(w.state())), healthy);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Oil),
        1
    );
}
