use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_core::{WonderKind, Yields};
use c6_rules::Feature;

fn mausoleum() -> WonderKind {
    stock_rules()
        .wonders
        .iter()
        .find(|d| d.key == "halicarnassus_mausoleum")
        .unwrap()
        .kind
}

fn harbor(w: &mut WorldMut<'_>, city: CityId) {
    let coast = PlotId::new(51);
    w.set_terrain(coast, Terrain::Coast, false);
    economy::complete_item(
        w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Harbor,
            plot: coast,
        },
    );
    w.edit_player_facts(A, |facts| {
        facts
            .civics
            .insert(c6_core::CivicKind::DefensiveTactics.index())
    });
}

#[test]
fn adjacent_harbor_and_live_local_coast_yields_exclude_lakes() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, A, 9);
        found(w, B, 15);
        harbor(w, city);
        for x in [1, 8] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_terrain(PlotId::new(74 + 24), Terrain::Coast, false);
        w.set_feature(PlotId::new(98), Feature::Lake);
        city
    });
    let kind = mausoleum();
    let item = |p| ProductionItem::Wonder { kind, plot: p };
    economy::can_produce(r, sim.state(), city, item(plot(3))).unwrap();
    assert!(economy::can_produce(r, sim.state(), city, item(PlotId::new(99))).is_err());
    let mut state = sim.snapshot();
    economy::complete_item(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        city,
        item(plot(3)),
    );
    for (p, delta) in [
        (plot(1), Yields::whole(0, 0, 0, 1, 1, 1)),
        (plot(8), Yields::ZERO),
        (PlotId::new(98), Yields::ZERO),
    ] {
        let yields = |s: &GameState| economy::plot_yields(r, s, p, Some(A));
        assert_eq!(yields(&state), yields(sim.state()) + delta);
    }
}

#[test]
fn engineers_recruited_after_completion_gain_one_charge_other_people_do_not() {
    for (key, extra) in [("gustave_eiffel", 1), ("euclid", 0)] {
        let (sim, _, unit) = actions::setup(key, None, |w, city| {
            w.complete_wonder(mausoleum(), city, plot(1))
        });
        let base = sim
            .state()
            .great_people()
            .individual(unit)
            .unwrap()
            .definition()
            .unwrap()
            .action_charges;
        assert_eq!(
            restore(&sim, A).state().units().get(unit).unwrap().charges,
            base + extra
        );
    }
}
#[test]
fn eiffel_finishing_mausoleum_receives_a_bonus_only_if_not_already_expended() {
    for charges in [1, 2] {
        let (sim, city, unit) = actions::setup("gustave_eiffel", None, harbor);
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_unit(unit, |u| u.charges = charges);
        let mut sim = Simulator::from_snapshot(state);
        let item = ProductionItem::Wonder {
            kind: mausoleum(),
            plot: plot(3),
        };
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .unwrap();
        assert_eq!(sim.state().wonder_city(mausoleum()), Some(city));
        assert_eq!(
            sim.state().units().get(unit).map(|u| u.charges),
            (charges == 2).then_some(2)
        );
    }
}
#[test]
fn captured_wonder_transfers_charges_to_existing_engineers_and_raze_retracts_them() {
    let r = stock_rules();
    let engineer = r.great_people_units[G::Engineer as usize].unwrap();
    let (mut sim, (a, b, city, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        let city = found(w, B, 8);
        w.complete_wonder(mausoleum(), city, plot(9));
        w.edit_city(city, |c| c.hp = 1);
        let a = spawn(w, A, engineer, 2);
        let b = spawn(w, B, engineer, 15);
        w.edit_unit(a, |u| u.charges = 1);
        w.edit_unit(b, |u| u.charges = 1);
        w.set_war(A, B, true);
        (a, b, city, spawn(w, A, c6_core::UnitKind::Warrior, 7))
    });
    attack(&mut sim, attacker, 8);
    assert_eq!(sim.state().units().get(a).unwrap().charges, 2);
    assert_eq!(sim.state().units().get(b).unwrap().charges, 0);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: c6_sim::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(a).unwrap().charges, 1);
}

#[test]
fn both_space_engineer_charges_stack_with_kwolek_at_full_fixed_point_precision() {
    use c6_rules::{DistrictRole, great_people::actions::Legacy};
    let r = stock_rules();
    for (key, role, bonus) in [
        ("robert_goddard", DistrictRole::IndustrialZone, 51),
        ("wernher_von_braun", DistrictRole::Spaceport, 256),
    ] {
        let (mut sim, city, unit) = actions::setup(key, Some(role), |w, city| {
            w.complete_wonder(mausoleum(), city, plot(1));
            w.retire_person(A, Legacy::SpaceProduction);
            w.edit_player_facts(A, |facts| {
                facts.techs.insert(c6_core::TechKind::Rocketry.index())
            });
            if role != DistrictRole::Spaceport {
                economy::complete_item(
                    w,
                    city,
                    ProductionItem::District {
                        kind: DistrictKind::Spaceport,
                        plot: PlotId::new(98),
                    },
                );
            }
        });
        sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .unwrap();
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_unit(unit, |u| u.movement = MovementPoints::ONE);
        let mut sim = Simulator::from_snapshot(s);
        actions::activate(&mut sim, unit);
        let item = ProductionItem::Project(c6_core::ProjectKind::EarthSatellite);
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        let mut s = sim.snapshot();
        economy::credit_production(
            &mut s.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
            city,
            25600,
        );
        let order = s.cities().get(city).unwrap().active_order();
        if bonus == 256 {
            assert!(order.is_none());
            assert_eq!(s.players().get(A).unwrap().space.space_stage, 1);
        } else {
            assert_eq!(order.unwrap().progress, (512 + 2 * bonus) * 100);
        }
    }
}

#[test]
fn both_industrial_activations_stack_locally_and_survive_repair() {
    use c6_rules::DistrictRole::IndustrialZone;
    let r = stock_rules();
    for (name, building) in [
        ("leonardo_da_vinci", BuildingKind::Workshop),
        ("james_watt", BuildingKind::Factory),
    ] {
        let (mut sim, city, unit) = actions::setup(name, Some(IndustrialZone), |w, c| {
            w.complete_wonder(mausoleum(), c, plot(1));
            if building == BuildingKind::Workshop {
                w.add_city_building(c, BuildingKind::Workshop);
            }
            let other = found(w, A, 8);
            w.add_city_building(other, BuildingKind::Arena);
        });
        let other = sim.state().players().get(A).unwrap().cities[1];
        let nearby = economy::city_yields(r, sim.state(), other);
        let before = economy::city_yields(r, sim.state(), city);
        for n in 1..=2 {
            sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
                .unwrap();
            sim = restore(&sim, A);
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let output = v.building_output(city, building).unwrap();
            let change = v.city_yields(city) - before;
            if building == BuildingKind::Workshop {
                assert_eq!(output.culture, 300 * n);
                assert_eq!(change.culture, output.culture);
                assert_eq!(v.city_yields(other), nearby);
            } else {
                // Activation one creates the Factory before its first
                // power refresh. Activation two only adds a local grant.
                let regional = if n == 1 { 600 } else { 300 };
                assert_eq!(output.production, regional + 200 * n);
                assert_eq!(
                    change.production,
                    output.production + r.building(BuildingKind::Workshop).yields.production
                );
                assert_eq!(
                    v.city_yields(other).production,
                    nearby.production + regional
                );
            }
            if n == 1 {
                let mut s = sim.snapshot();
                if building == BuildingKind::Factory {
                    economy::power::settle(
                        &mut s.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
                        A,
                    );
                    assert_eq!(
                        economy::city_yields(r, &s, other).production,
                        nearby.production + 300
                    );
                    assert_eq!(
                        economy::building_output(r, &s, city, building)
                            .unwrap()
                            .production,
                        500
                    );
                }
                s.world_mut(&mut c6_sim::SimRuntime::setup())
                    .edit_unit(unit, |u| u.movement = MovementPoints::ONE);
                sim = Simulator::from_snapshot(s);
            }
        }
        assert!(sim.state().units().get(unit).is_none());
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let expected = economy::city_yields(r, w.state(), city);
        w.pillage_building(city, building);
        let lost = expected - economy::city_yields(r, w.state(), city);
        assert_eq!(economy::city_yields(r, w.state(), other), nearby);
        assert_eq!(
            lost,
            economy::building_output(r, w.state(), city, building).unwrap()
        );
        economy::complete_item(&mut w, city, ProductionItem::RepairBuilding(building));
        if building == BuildingKind::Factory {
            // The pillaged snapshot had no Factory demand. As with a
            // new grant, repair gets powered output until recalculation.
            assert_eq!(
                economy::city_yields(r, w.state(), city).production,
                expected.production + 300
            );
            assert_eq!(
                economy::city_yields(r, w.state(), other).production,
                nearby.production + 600
            );
            economy::power::settle(&mut w, A);
            assert_eq!(
                economy::city_yields(r, w.state(), other).production,
                nearby.production + 300
            );
        }
        assert_eq!(expected, economy::city_yields(r, w.state(), city));
    }
}
