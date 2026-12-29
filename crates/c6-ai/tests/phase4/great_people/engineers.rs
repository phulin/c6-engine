use super::actions::{activate, setup};
use super::*;
use c6_rules::{Channel, DistrictRole::*, GovernorKind, GovernorPromotion};
use c6_sim::{CityOrder, UnitOrder};
use c6_sim::{modifiers, progression::parks};

#[test]
fn extra_districts_go_to_the_host_and_eurekas_go_to_the_owner() {
    let (r, ids) = stock_rules();
    for (key, tech) in [("bi_sheng", ids.printing), ("ada_lovelace", ids.computers)] {
        let (mut sim, city, u) = setup(key, Some(Center), |w, city| {
            w.player_mut(A).unwrap().insert_tech(ids.writing);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: ids.commercial_hub,
                    plot: plot(1),
                },
            );
        });
        let item = ProductionItem::District {
            kind: ids.campus,
            plot: plot(3),
        };
        assert!(economy::can_produce(r, sim.state(), city, item).is_err());
        activate(&mut sim, u);
        economy::can_produce(r, sim.state(), city, item).unwrap();
        assert!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(tech.index())
        );
    }
}

#[test]
fn local_housing_amenities_and_appeal_affect_actual_outputs() {
    let (r, _) = stock_rules();
    for (key, housing, amenities, appeal) in [
        ("john_a_roebling", 2, 1, 0),
        ("jane_drew", 4, 3, 0),
        ("alvar_aalto", 0, 0, 1),
        ("charles_correa", 0, 0, 2),
    ] {
        let (mut sim, city, unit) = setup(key, Some(Center), |_, _| {});
        let output = |s: &GameState| {
            [
                economy::city_housing(r, s, city),
                economy::city_net_amenities(r, s, city),
                parks::appeal(r, s, plot(3)),
            ]
        };
        let [h, a, p] = output(sim.state());
        sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .unwrap();
        assert_eq!(
            output(restore(&sim, A).state()),
            [h + housing, a + amenities, p + appeal]
        );
        if key == "john_a_roebling" {
            assert_eq!(sim.state().units().get(unit).unwrap().charges, 1);
        }
    }
}

#[test]
fn james_builds_both_walls_and_cannot_return_to_the_same_castle() {
    let (_, ids) = stock_rules();
    let (mut sim, city, unit) = setup("james_of_st_george", Some(Center), |w, _| {
        w.set_world_era(Era::Medieval);
    });
    assert!(
        economy::construction::forecast_building(
            stock_rules().0,
            sim.state(),
            sim.state().cities().get(city).unwrap(),
            ids.medieval_walls
        )
        .is_none()
    );
    sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(ids.ancient_walls) && c.has_building(ids.medieval_walls));
    assert!(c.building_eras.ends_with(&[
        (ids.medieval_walls, Era::Medieval),
        (ids.ancient_walls, Era::Medieval)
    ]));
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    assert!(
        Simulator::from_snapshot(state)
            .validate(A, &Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .is_err()
    );
}

#[test]
fn great_engineers_can_only_rush_the_active_wonder_on_its_own_site() {
    let (r, ids) = stock_rules();
    let k = r
        .wonders
        .iter()
        .find(|w| w.key == "hanging_gardens")
        .unwrap()
        .kind;
    for (key, amount) in [
        ("isidore_of_miletus", 21500),
        ("imhotep", 35000),
        ("filippo_brunelleschi", 31500),
        ("gustave_eiffel", 48000),
    ] {
        let (mut sim, city, unit) = setup(key, None, |w, _| {
            w.set_river(plot(3), c6_core::Direction::East);
            w.player_mut(A)
                .unwrap()
                .insert_tech(r.wonder(k).prereq_tech.unwrap());
        });
        let item = ProductionItem::Wonder {
            kind: k,
            plot: plot(3),
        };
        let command = Command::Unit(UnitOrder::ActivateGreatPerson { unit });
        assert!(sim.validate(A, &command).is_err());
        sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
            .unwrap();
        assert!(sim.validate(A, &command).is_ok());
        sim.execute(
            A,
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(ids.warrior),
            }),
        )
        .unwrap();
        assert!(sim.validate(A, &command).is_err());
        sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
            .unwrap();
        sim.execute(A, command).unwrap();
        assert_eq!(sim.state().units().get(unit).unwrap().charges, 1);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.production_overflow, 0);
        if amount < r.wonder(k).cost * 100 {
            assert_eq!(c.queue[0].progress, amount);
        } else {
            assert_eq!(sim.state().wonder_city(k), Some(city));
        }
    }
}

#[test]
fn space_engineers_grant_bonuses_and_require_active_projects_for_direct_production() {
    let (r, ids) = stock_rules();
    for (key, role, percent) in [
        ("robert_goddard", IndustrialZone, 20),
        ("wernher_von_braun", Spaceport, 100),
    ] {
        let (mut sim, city, unit) = setup(key, Some(role), |_, _| {});
        activate(&mut sim, unit);
        assert_eq!(
            modifiers::sum_i32(
                r,
                sim.state(),
                c6_rules::TargetKind::City,
                Channel::SpaceProductionPercent,
                &modifiers::EvalContext::for_city(A, city)
            ),
            percent
        );
        if key == "robert_goddard" {
            assert!(
                sim.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .tech_boosts
                    .contains(ids.rocketry.index())
            );
        }
    }
    let (mut sim, city, unit) = setup("sergei_korolev", Some(Spaceport), |w, _| {
        w.player_mut(A).unwrap().insert_tech(ids.rocketry);
    });
    assert!(
        sim.validate(A, &Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
            .is_err()
    );
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Project(ids.earth_satellite),
        }),
    )
    .unwrap();
    activate(&mut sim, unit);
    assert_eq!(sim.state().players().get(A).unwrap().space.space_stage, 1);
    assert_eq!(
        sim.state().cities().get(city).unwrap().production_overflow,
        0
    );
}

#[test]
fn da_vinci_and_watt_modify_workshop_and_factory_outputs() {
    let (r, ids) = stock_rules();
    let (mut sim, city, unit) = setup("leonardo_da_vinci", Some(IndustrialZone), |w, c| {
        w.add_city_building(c, ids.workshop);
    });
    let before = economy::city_yields(r, sim.state(), city);
    activate(&mut sim, unit);
    assert_eq!(
        economy::city_yields(r, sim.state(), city).culture - before.culture,
        300
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(
        r.techs
            .iter()
            .filter(|d| d.era == Era::Modern && p.tech_boosts.contains(d.kind.index()))
            .count(),
        1
    );
    let (mut sim, city, unit) = setup("james_watt", Some(IndustrialZone), |w, _| {
        let recipient = found(w, A, 8);
        w.add_city_building(recipient, ids.arena);
    });
    let recipient = sim.state().players().get(A).unwrap().cities[1];
    let source_before = economy::city_yields(r, sim.state(), city);
    let recipient_before = economy::city_yields(r, sim.state(), recipient);
    activate(&mut sim, unit);
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(ids.workshop) && c.has_building(ids.factory));
    // The host's previous demand list is still empty. Both cities
    // receive powered Factory output. Only the host adds Watt's +2.
    let check = |s: &GameState, factory| {
        assert_eq!(
            economy::city_yields(r, s, city).production - source_before.production,
            factory + 200 + r.building(ids.workshop).yields.production
        );
        assert_eq!(
            economy::city_yields(r, s, recipient).production - recipient_before.production,
            factory
        );
    };
    assert_eq!(c.required_power(r), 0);
    check(sim.state(), 600);
    let mut s = sim.snapshot();
    economy::power::settle(r, &mut s.world_mut(&mut DeltaLog::new()), A);
    assert_eq!(s.cities().get(city).unwrap().required_power(r), 2);
    check(&s, 300);
}

#[test]
fn tesla_and_paxton_extend_effects_from_district_not_city_center() {
    let (r, ids) = stock_rules();
    for (key, kind) in [
        ("nikola_tesla", ids.industrial_zone),
        ("joseph_paxton", ids.entertainment_complex),
    ] {
        let (mut sim, _, unit) = setup(key, None, |w, city| {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(3),
                },
            );
            if kind == ids.industrial_zone {
                w.add_city_building(city, ids.factory);
            } else {
                for name in ["zoo", "stadium"] {
                    w.add_city_building(
                        city,
                        r.buildings.iter().find(|b| b.key == name).unwrap().kind,
                    );
                }
            }
            w.edit_city(city, |c| c.power_supplied = 2);
            let recipient = found(w, A, 12);
            w.add_city_building(recipient, ids.arena);
        });
        let recipient = sim.state().players().get(A).unwrap().cities[1];
        let before = economy::city_yields(r, sim.state(), recipient);
        let amenities = economy::city_net_amenities(r, sim.state(), recipient);
        activate(&mut sim, unit);
        let sim = restore(&sim, A);
        if kind == ids.industrial_zone {
            assert_eq!(
                economy::city_yields(r, sim.state(), recipient).production - before.production,
                800
            );
        } else {
            assert_eq!(
                economy::city_net_amenities(r, sim.state(), recipient) - amenities,
                6
            );
        }
    }
}

#[test]
fn magnus_stacks_production_by_plant_and_factory_and_only_improves_local_power_plant() {
    let (r, ids) = stock_rules();
    let (sim, target) = scenario(&[PlayerKind::Major; 2], |w| {
        let target = found(w, A, 2);
        let source = found(w, A, 8);
        found(w, B, 18);
        for (city, x, plant) in [(target, 3, ids.oil_plant), (source, 7, ids.nuclear_plant)] {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: ids.industrial_zone,
                    plot: plot(x),
                },
            );
            w.add_city_building(city, ids.factory);
            w.add_city_building(city, plant);
        }
        target
    });
    let before = economy::city_yields(r, sim.state(), target);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let g = GovernorKind::Magnus;
    {
        w.edit_governors(A, |gov, assignments| {
            assignments[g as usize] = target;
            gov.sites.push((g, target, g.turns_to_establish()));
            gov.earned[g as usize] = GovernorPromotion::Industrialist.bit();
        });
    }
    let industrialist = economy::city_yields(r, w.state(), target);
    assert_eq!(industrialist.production - before.production, 100);
    w.edit_governors(A, |gov, _| {
        gov.earned[g as usize] |= GovernorPromotion::VerticalIntegration.bit()
    });
    let vertical = economy::city_yields(r, w.state(), target);
    assert_eq!(vertical.production - industrialist.production, 700);
    assert_eq!(vertical.science, before.science);
}

#[test]
fn sinan_annexes_neutral_and_rival_plots_and_preserves_finished_districts() {
    let (r, ids) = stock_rules();
    let (mut sim, city, unit) = setup("mimar_sinan", Some(Center), |w, _| {
        let victim = w.state().players().get(B).unwrap().capital;
        w.claim_plot_for_city(victim, plot(4));
        w.set_improvement(plot(4), ids.farm);
        w.set_improvement_pillaged(plot(4), true);
        let other = PlotId::new(4 * 24 + 3);
        w.claim_plot_for_city(victim, other);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            victim,
            ProductionItem::District {
                kind: ids.campus,
                plot: other,
            },
        );
    });
    activate(&mut sim, unit);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    economy::complete_item(
        r,
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind: ids.industrial_zone,
            plot: plot(3),
        },
    );
    let s = w.state();
    let b = s.board();
    assert_eq!(b.city_owner(plot(4)), Some(city));
    assert_eq!(b.improvement_owner(plot(4)), Some(A));
    assert!(b.is_improvement_pillaged(plot(4)));
    assert_eq!(b.owner(PlotId::new(4 * 24 + 3)), Some(B));
    assert_eq!(b.owner(PlotId::new(2 * 24 + 3)), Some(A));
    assert_eq!(s.diplomacy().get(A, B).history.tiles_culture_bombed, 1);
    assert!(
        !s.cities()
            .get(s.players().get(B).unwrap().capital)
            .unwrap()
            .territory
            .contains(&plot(4))
    );
}

#[test]
fn tesla_extends_fuel_dispatch_to_nine_tiles_but_not_ten() {
    let (r, ids) = stock_rules();
    let (mut sim, _, unit) = setup("nikola_tesla", Some(IndustrialZone), |w, host| {
        w.add_city_building(host, ids.coal_plant);
        w.player_mut(A).unwrap().strategic_stock_mut()[ids.coal.index()] = 10;
        for x in [12, 13] {
            let c = found(w, A, x);
            w.add_city_building(c, ids.research_lab);
        }
    });
    let dispatch = |sim: &Simulator| {
        let mut state = sim.snapshot();
        economy::power::settle(r, &mut state.world_mut(&mut DeltaLog::new()), A);
        let cities = &state.players().get(A).unwrap().cities;
        [1, 2].map(|i| state.cities().get(cities[i]).unwrap().power_supplied)
    };
    assert_eq!(dispatch(&sim), [0, 0]);
    activate(&mut sim, unit);
    assert_eq!(
        dispatch(&restore(&sim, A)),
        [r.building(ids.research_lab).power_demand, 0]
    );
}

#[test]
fn korolev_scales_incoming_overflow_and_grant_once_before_finishing() {
    use c6_rules::great_people::actions::Legacy;
    let (r, i) = stock_rules();
    let (mut sim, city, unit) = setup("sergei_korolev", Some(Spaceport), |w, c| {
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(r.project(i.exoplanet).prereq_tech.unwrap());
        p.space_mut().space_stage = 3;
        w.retire_person(A, Legacy::RocketEngineering);
        w.edit_city(c, |c| c.production_overflow = 100);
    });
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Project(i.exoplanet),
        }),
    )
    .unwrap();
    activate(&mut sim, unit);
    let c = sim.state().cities().get(city).unwrap();
    let q = c.active_order().unwrap();
    assert_eq!(q.progress * 64 + i32::from(q.fraction), 1501 * 307 * 25);
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
}

#[test]
fn district_grants_follow_modifier_order_and_require_an_uncontaminated_host() {
    let (_, i) = stock_rules();
    for (key, role, first, second) in [
        ("james_watt", IndustrialZone, i.factory, i.workshop),
        ("giovanni_de_medici", CommercialHub, i.bank, i.market),
        ("isaac_newton", Campus, i.library, i.university),
    ] {
        for fallout in [false, true] {
            let (mut sim, city, unit) = setup(key, Some(role), |w, _| {
                w.set_world_era(Era::Medieval);
                if fallout {
                    w.set_fallout(plot(3), 5);
                }
            });
            activate(&mut sim, unit);
            let c = sim.state().cities().get(city).unwrap();
            assert_eq!(c.has_building(first), !fallout, "{key}");
            assert_eq!(c.has_building(second), !fallout, "{key}");
            if !fallout {
                assert!(
                    c.building_eras
                        .ends_with(&[(first, Era::Medieval), (second, Era::Medieval)]),
                    "{key}"
                );
            }
        }
    }
}
