use super::*;
use c6_core::RouteTier;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, UnitKind};
use c6_rules::Feature;
use c6_sim::UnitOrder;
use c6_sim::state::{
    ProductionOrder,
    climate::{Consumption, Fuel, Lowland, MapSize},
};

fn rising(w: &mut WorldMut<'_>, phase: u8) -> CityId {
    let r = stock_rules();
    let city = found(w, A, 2);
    let other = found(w, B, 17);
    for (id, owner) in [(city, A), (other, B)] {
        w.append_city_order(
            id,
            ProductionOrder {
                item: Train(UnitKind::Warrior),
                cost: 100_000,
                progress: 0,
                fraction: 0,
            },
        );
        w.set_current_tech(owner, Some(c6_core::TechKind::Rocketry));
        w.set_current_civic(owner, Some(r.civics.last().unwrap().kind));
    }
    w.set_climate_fixture(phase, Some(MapSize::Duel), 0);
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
    city
}

fn round(sim: &mut Simulator, phase: u8) {
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();

    let saved = serde_json::to_vec(sim.state()).unwrap();
    *sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    assert_eq!(sim.state().climate().phase, phase);
}

#[test]
fn sea_ice_melts_in_its_scheduled_phase_and_only_unprotected_lowlands_flood() {
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        rising(w, 0);
        for x in [1, 2, 3] {
            w.set_lowland(plot(x), Lowland::OneMeter);
        }
        w.set_lowland(plot(4), Lowland::TwoMeters);
        for x in [6, 7] {
            w.set_terrain(plot(x), Terrain::Ocean, false);
            w.set_feature(plot(x), Feature::Ice);
        }
        w.add_melting_ice(plot(6), 1);
        w.set_route(plot(3), RouteTier::Railroad);
        w.set_improvement(plot(3), ImprovementKind::Farm);
        spawn(w, A, UnitKind::Builder, 3)
    });
    round(&mut sim, 1);
    let b = sim.state().board();
    assert!(b.is_navigable_water(plot(6)));
    assert!(!b.is_navigable_water(plot(7)));
    assert_eq!(b.flooded_count(), 0);
    round(&mut sim, 2);
    let b = sim.state().board();
    assert_eq!(b.flooded_count(), 2);
    assert!(!b.is_flooded(plot(2)));
    assert!(!b.is_flooded(plot(4)));
    assert!(b.is_improvement_pillaged(plot(3)));
    assert_eq!(b.route_tier(plot(3)), RouteTier::Railroad);
    assert_eq!(b.route(plot(3)), RouteTier::None);
    assert!(
        sim.validate(
            A,
            &Command::Unit(UnitOrder::BuilderAction {
                builder,
                action: c6_sim::BuilderAction::RepairImprovement
            })
        )
        .is_err()
    );
    let before = sim.state().units().get(builder).unwrap().charges;
    sim.execute(A, Command::Unit(UnitOrder::RepairRoute { unit: builder }))
        .unwrap();
    assert_eq!(sim.state().board().route(plot(3)), RouteTier::Railroad);
    assert_eq!(sim.state().units().get(builder).unwrap().charges, before);
    assert!(sim.state().units().get(builder).unwrap().movement.is_zero());
}

#[test]
fn submerged_district_loses_buildings_but_keeps_oil_and_valid_occupants() {
    let (mut sim, (city, district, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = rising(w, 1);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
        );
        w.add_city_building(city, BuildingKind::Library);
        w.set_lowland(plot(3), Lowland::OneMeter);
        w.set_lowland(plot(1), Lowland::OneMeter);
        w.set_resource(plot(1), ResourceKind::Oil);
        w.set_improvement(plot(1), ImprovementKind::Mine);
        w.set_resource(plot(3), ResourceKind::Iron);
        w.set_route(plot(3), RouteTier::Classical);
        w.set_river(plot(3), c6_core::Direction::East);
        w.set_cliff(plot(3), c6_core::Direction::West);
        let district = w.state().board().district(plot(3)).unwrap();
        (city, district, spawn(w, A, UnitKind::Warrior, 3))
    });
    round(&mut sim, 2);
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .pillaged_buildings
            .contains(BuildingKind::Library.index())
    );
    assert!(
        economy::can_produce(sim.state(), city, ProductionItem::RepairDistrict(district)).is_err()
    );
    round(&mut sim, 3);
    round(&mut sim, 4);
    let b = sim.state().board();
    assert_eq!((b.flooded_count(), b.submerged_count()), (0, 2));
    assert_eq!(b.terrain(plot(3)), Terrain::Coast);
    assert_eq!(b.resource(plot(3)), None);
    assert_eq!(b.improvement(plot(1)), None);
    assert_eq!(b.resource(plot(1)), Some(ResourceKind::Oil));
    assert_eq!(b.route_tier(plot(3)), RouteTier::None);
    assert!(!b.has_any_river(plot(3)));
    assert!(!b.has_river_edge(plot(4), c6_core::Direction::West));
    assert!(!b.has_cliff_edge(plot(3), c6_core::Direction::West));
    assert!(!b.has_cliff_edge(plot(2), c6_core::Direction::East));
    assert_eq!(b.district(plot(3)), None);
    assert!(sim.state().districts().get(district).is_none());
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(BuildingKind::Library)
    );
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(3));
}

#[test]
fn barrier_reprices_in_progress_drains_floods_but_does_not_repair_or_raise_submerged_tiles() {
    let r = stock_rules();
    let barrier = r
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap();
    let item = Building(barrier.kind);
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = rising(w, 1);
        w.grant_tech(A, barrier.prereq_tech.unwrap());
        assert!(economy::can_produce(w.state(), city, item).is_err());
        w.set_lowland(plot(1), Lowland::OneMeter);
        w.set_lowland(plot(3), Lowland::TwoMeters);
        w.set_improvement(plot(3), ImprovementKind::Farm);
        city
    });
    set(&mut sim, city, item);
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0].cost, 32000);
    for phase in 2..=4 {
        round(&mut sim, phase);
    }
    let order = sim.state().cities().get(city).unwrap().queue[0];
    assert_eq!(order.cost, 80000);
    assert!(sim.state().board().is_flooded(plot(3)));
    assert_eq!(credit(&mut sim, city, 80000), Some(item));
    let b = sim.state().board();
    assert!(b.is_submerged(plot(1)));
    assert!(!b.is_flooded(plot(3)));
    assert!(b.is_improvement_pillaged(plot(3)));
    set(&mut sim, city, Train(UnitKind::Warrior));
    round(&mut sim, 5);
    round(&mut sim, 6);
    assert!(!sim.state().board().is_submerged(plot(3)));
}

#[test]
fn barrier_scores_once_for_preventing_floods_but_not_submersion() {
    let barrier = stock_rules()
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap()
        .kind;
    for phase in [1, 3] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = rising(w, phase);
            for x in [1, 3] {
                w.set_lowland(plot(x), Lowland::OneMeter);
            }
            w.add_city_building(city, barrier);
        });
        let before = sim.state().players().get(A).unwrap().ages.era_score;
        round(&mut sim, phase + 1);
        assert_eq!(
            sim.state().players().get(A).unwrap().ages.era_score,
            before + u32::from(phase == 1)
        );
        assert!(!sim.state().board().is_flooded(plot(3)));
    }
}

#[test]
fn submergence_validates_before_water_replaces_land_and_relocates_idle_trade_layer() {
    let (mut sim, (escort, builder, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        rising(w, 3);
        w.set_lowland(plot(3), Lowland::OneMeter);
        let escort = spawn(w, A, UnitKind::Warrior, 3);
        let builder = spawn(w, A, UnitKind::Builder, 3);
        w.link_escort(escort, builder);
        for id in [escort, builder] {
            w.set_unit_orders(id, UnitOrders::SLEEP);
        }
        let trader = spawn(w, A, UnitKind::Trader, 3);
        w.set_unit_orders(trader, UnitOrders::SLEEP);
        (escort, builder, trader)
    });
    round(&mut sim, 4);
    let s = sim.state();
    assert_eq!(s.board().terrain(plot(3)), Terrain::Coast);
    for id in [escort, builder] {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.plot, plot(3));
        assert_eq!(u.orders, UnitOrders::SLEEP);
        assert!(!u.embarked);
    }
    assert_eq!(
        s.escort_group(escort).members().collect::<Vec<_>>(),
        [escort, builder]
    );
    let u = s.units().get(trader).unwrap();
    assert_eq!(u.plot, plot(2));
    assert_eq!(u.orders, UnitOrders::IDLE);
}

#[test]
fn submergence_aborts_district_jobs_but_keeps_the_station_and_city_operations() {
    use c6_sim::state::espionage::{Assignment, Mission, Spy, Station};
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = rising(w, 3);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::CommercialHub,
                plot: plot(3),
            },
        );
        w.set_lowland(plot(3), Lowland::OneMeter);
        let id = w.state().board().district(plot(3)).unwrap();
        for (actor, mission) in [
            (A, Mission::GuardDistrict(id)),
            (B, Mission::SiphonFunds),
            (A, Mission::Counterspy),
        ] {
            w.recruit_spy(
                actor,
                Spy {
                    station: Some(Station {
                        city,
                        owner: A,
                        assignment: Some(Assignment {
                            mission,
                            completes: 50,
                            siphon: 11,
                        }),
                    }),
                    ..Default::default()
                },
            );
        }
        city
    });
    round(&mut sim, 4);
    let station = |owner, index: usize| {
        sim.state().players().get(owner).unwrap().espionage.spies[index]
            .unwrap()
            .station
            .unwrap()
    };
    for actor in [A, B] {
        let s = station(actor, 0);
        assert_eq!(s.city, city);
        assert!(s.assignment.is_none());
    }
    assert_eq!(
        station(A, 1).assignment.unwrap().mission,
        Mission::Counterspy
    );
}

#[test]
fn a_flooded_airstrip_rebases_aircraft_at_activation_while_an_unaffected_patrol_stays() {
    use c6_sim::state::air::Base;
    let (mut sim, (city, plane, patrol)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = rising(w, 1);
        w.set_lowland(plot(3), Lowland::OneMeter);
        w.set_improvement(plot(3), ImprovementKind::Airstrip);
        let plane = spawn(w, A, UnitKind::Fighter, 3);
        w.base_aircraft(plane, Base::Airstrip(plot(3)));
        let patrol = spawn(w, A, UnitKind::Fighter, 1);
        w.set_improvement(plot(1), ImprovementKind::Airstrip);
        w.base_aircraft(patrol, Base::Airstrip(plot(1)));
        w.patrol(patrol, Some(plot(3)));
        (city, plane, patrol)
    });
    round(&mut sim, 2);
    assert!(sim.state().board().is_improvement_pillaged(plot(3)));
    assert_eq!(sim.state().flight(plane).unwrap().base, Base::Center(city));
    for phase in 3..=4 {
        round(&mut sim, phase);
    }
    assert_eq!(
        sim.state().flight(patrol).unwrap().base,
        Base::Airstrip(plot(1))
    );
    assert_eq!(sim.state().flight(patrol).unwrap().patrol, Some(plot(3)));
}

#[test]
fn removing_a_canal_revalidates_the_ship_before_coast_is_installed() {
    let r = stock_rules();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::Canal)
        .unwrap()
        .kind;
    let (mut sim, ship) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = rising(w, 3);
        w.set_terrain(plot(4), Terrain::Coast, false);
        economy::complete_item(
            w,
            city,
            District {
                kind,
                plot: plot(3),
            },
        );
        w.set_lowland(plot(3), Lowland::OneMeter);
        let id = spawn(w, A, UnitKind::Galley, 3);
        w.set_unit_orders(id, UnitOrders::SLEEP);
        id
    });
    round(&mut sim, 4);
    let u = sim.state().units().get(ship).unwrap();
    assert_eq!(u.plot, plot(4));
    assert_eq!(u.orders, UnitOrders::SLEEP);
}

// Windows 53, 1605709. The old harbor applied its plot requirements
// before the wheat farm became coast.
#[test]
fn existing_harbor_bonuses_do_not_attach_to_newly_submerged_land() {
    for earlier in [true, false] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = rising(w, 3);
            w.set_lowland(plot(3), Lowland::OneMeter);
            if earlier {
                w.add_city_building(city, BuildingKind::Lighthouse);
                w.add_city_building(city, BuildingKind::Shipyard);
            }
            city
        });
        round(&mut sim, 4);
        let mut state = sim.snapshot();
        if !earlier {
            let mut rt = c6_sim::SimRuntime::rebuild(&state);
            let mut w = state.world_mut(&mut rt);
            w.add_city_building(city, BuildingKind::Lighthouse);
            w.add_city_building(city, BuildingKind::Shipyard);
        }
        let yields = economy::plot_yields(&state, plot(3), Some(A));
        assert_eq!(
            (yields.food, yields.production),
            if earlier { (100, 0) } else { (200, 100) }
        );
    }
}
