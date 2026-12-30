use super::*;
use c6_core::{BuildingKind, DistrictKind, ProjectKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Device, WeaponProject};
use c6_sim::CityOrder;
use c6_sim::diplomacy::deals::Order::Offer;
use c6_sim::state::diplomacy::{Payment, Terms};

fn iron(amount: i32) -> (Simulator, (CityId, CityId, UnitId)) {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 9);
        found(w, B, 17);
        w.set_met(A, B);
        let unit = spawn(w, A, UnitKind::Warrior, 3);
        {
            w.grant_tech(A, TechKind::IronWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                amount,
            );
            w.set_gold(A, 100_000);
        };
        (city, other, unit)
    })
}

fn balance(sim: &Simulator, resource: c6_core::ResourceKind) -> (i32, i32) {
    let v = PlayerView::from_simulator(sim, A).unwrap();
    (
        v.player().strategic_amount(resource),
        v.available_strategic_resource(resource),
    )
}

#[test]
fn holding_iron_blocks_training_purchase_upgrade_and_trade_until_cancelled() {
    let r = stock_rules();
    let (mut sim, (city, other, warrior)) = iron(20);
    let item = Train(UnitKind::Swordsman);
    let offer = Command::Deal(Offer {
        to: B,
        terms: Terms {
            give: Payment {
                resources: vec![(ResourceKind::Iron, 1)],
                ..Default::default()
            },
            ..Default::default()
        },
    });
    set(&mut sim, city, item);
    assert_eq!(balance(&sim, ResourceKind::Iron), (20, 0));
    let before = sim.snapshot();
    for cmd in [
        Command::City(CityOrder::Produce {
            append: false,
            city: other,
            item,
        }),
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item,
        }),
        offer.clone(),
    ] {
        assert!(sim.execute(A, cmd).is_err());
        assert_eq!(sim.state(), &before);
    }
    assert!(economy::actions::prepare_upgrade(r, sim.state(), A, warrior).is_err());
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(balance(&sim, ResourceKind::Iron), (20, 20));
    economy::actions::prepare_upgrade(r, sim.state(), A, warrior).unwrap();
    sim.execute(A, offer).unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city: other,
            item,
        }),
    )
    .unwrap();
    assert_eq!(balance(&sim, ResourceKind::Iron), (0, 0));
}

#[test]
fn pending_training_neither_holds_iron_nor_steals_it_on_promotion() {
    let (mut sim, (city, other, _)) = iron(20);
    let item = Train(UnitKind::Swordsman);
    set(&mut sim, city, Building(BuildingKind::Monument));
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item,
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item: Train(UnitKind::Builder),
        }),
    )
    .unwrap();
    assert_eq!(balance(&sim, ResourceKind::Iron), (20, 20));
    set(&mut sim, other, item);
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].item,
        Train(UnitKind::Builder)
    );
    assert_eq!(balance(&sim, ResourceKind::Iron), (20, 0));
}

#[test]
fn zero_credit_charges_again_until_invested_then_resumption_is_free() {
    let r = stock_rules();
    let item = Train(UnitKind::Swordsman);
    for amount in [20, 40, 60] {
        let (mut sim, (city, _, _)) = iron(amount);
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 0), None);
        assert_eq!(
            balance(&sim, ResourceKind::Iron),
            (amount - 20, amount - 20)
        );
        assert_eq!(credit(&mut sim, city, 1), None);
        let remaining = (amount - 40).max(0);
        assert_eq!(balance(&sim, ResourceKind::Iron), (remaining, remaining));
        set(&mut sim, city, Building(BuildingKind::Monument));
        credit(&mut sim, city, 100);
        set(&mut sim, city, item);
        assert_eq!(work(&sim, city), (1, 0));
        if remaining == 0 {
            assert!(
                sim.execute(
                    A,
                    Command::City(CityOrder::Purchase {
                        currency: c6_sim::economy::Currency::Gold,
                        city,
                        item
                    })
                )
                .is_err()
            );
        }
        assert_eq!(
            credit(&mut sim, city, 100 * r.unit(UnitKind::Swordsman).cost - 1),
            Some(item)
        );
        assert_eq!(balance(&sim, ResourceKind::Iron), (remaining, remaining));
    }
}

#[test]
fn reserved_uranium_survives_upkeep_and_plant_dispatch_then_pays_for_device() {
    let r = stock_rules();
    for d in [Device::Nuclear, Device::Thermonuclear] {
        let def = r
            .projects
            .iter()
            .find(|p| p.weapon == Some(WeaponProject::Produce(d, ResourceKind::Uranium)))
            .unwrap();
        let item = Project(def.kind);
        let (mut sim, city) = setup(|w, city| {
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::IndustrialZone,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, BuildingKind::NuclearPowerPlant);
            w.add_city_building(city, BuildingKind::Factory);
            let robot = r
                .units
                .iter()
                .find(|u| u.key == "giant_death_robot")
                .unwrap();
            spawn(w, A, robot.kind, 4);
            w.set_weapon_program(A, d, true);
            {
                if let Some(t) = def.prereq_tech {
                    w.grant_tech(A, t);
                }
            };
            {
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Uranium.index()) as u16),
                    d.cost() + 1,
                );
            };
        });
        set(&mut sim, city, item);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        economy::power::settle(&mut s.world_with_rules(r, &mut context), A);
        assert!(
            s.players()
                .get(A)
                .unwrap()
                .shortages
                .contains(ResourceKind::Uranium.index())
        );
        let c = s.cities().get(city).unwrap();
        assert!(c.power_demand > 0);
        assert_eq!(c.power_supplied, 0);
        sim = Simulator::from_snapshot(s);
        assert_eq!(balance(&sim, ResourceKind::Uranium), (d.cost(), 0));
        credit(&mut sim, city, 100);
        assert_eq!(balance(&sim, ResourceKind::Uranium), (0, 0));
        assert_eq!(credit(&mut sim, city, def.cost * 100), Some(item));
        assert_eq!(
            sim.state().players().get(A).unwrap().arsenal.weapons[d as usize],
            1
        );
        assert_eq!(balance(&sim, ResourceKind::Uranium), (0, 0));
    }
}

fn space_race(stage: u8) -> (Simulator, (CityId, CityId)) {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, A, 9);
        found(w, B, 17);
        for (city, x) in [(a, 3), (b, 10)] {
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Spaceport,
                    plot: plot(x),
                },
            );
        }
        {
            w.set_space_stage(A, stage);
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Aluminum.index()) as u16),
                30,
            );
        };
        for k in [
            ProjectKind::EarthSatellite,
            ProjectKind::LagrangeLaser,
            ProjectKind::TerrestrialLaser,
        ] {
            {
                w.grant_tech(A, r.project(k).prereq_tech.unwrap());
            };
        }
        (a, b)
    })
}

#[test]
fn only_one_city_can_launch_the_satellite_but_ground_stations_can_run_in_parallel() {
    let (mut sim, (a, b)) = space_race(0);
    let item = Project(ProjectKind::EarthSatellite);
    set(&mut sim, a, item);
    assert!(
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city: b,
                item
            })
        )
        .is_err()
    );
    set(&mut sim, a, Building(BuildingKind::Monument));
    set(&mut sim, b, item);
    let (mut sim, (a, b)) = space_race(4);
    for city in [a, b] {
        set(&mut sim, city, Project(ProjectKind::TerrestrialLaser));
    }
}

#[test]
fn laser_uses_aluminum_on_start_and_rechecks_only_after_interruption() {
    let r = stock_rules();
    let (mut sim, (city, _)) = space_race(4);
    let item = Project(ProjectKind::LagrangeLaser);
    set(&mut sim, city, item);
    assert_eq!(balance(&sim, ResourceKind::Aluminum), (30, 0));
    credit(&mut sim, city, 100);
    assert_eq!(balance(&sim, ResourceKind::Aluminum), (0, 0));
    let mut interrupted = Simulator::from_snapshot(sim.snapshot());
    set(
        &mut interrupted,
        city,
        Project(ProjectKind::TerrestrialLaser),
    );
    assert!(
        interrupted
            .execute(
                A,
                Command::City(CityOrder::Produce {
                    append: false,
                    city,
                    item
                })
            )
            .is_err()
    );
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item: Train(UnitKind::Builder),
        }),
    )
    .unwrap();
    assert_eq!(
        credit(
            &mut sim,
            city,
            r.project(ProjectKind::LagrangeLaser).cost * 100
        ),
        Some(item)
    );
    assert_eq!(
        sim.state().players().get(A).unwrap().space.lagrange_lasers,
        1
    );
    assert_eq!(balance(&sim, ResourceKind::Aluminum), (0, 0));
}

#[test]
fn stockpile_limit_trims_only_free_stock_at_end_of_activation() {
    let (mut sim, city) = setup(|w, city| {
        w.add_city_building(city, BuildingKind::Barracks);
        w.set_resource(plot(2), ResourceKind::Iron);
        {
            w.set_current_tech(A, Some(TechKind::Pottery));
            w.set_current_civic(A, Some(c6_core::CivicKind::CodeOfLaws));
        };
        {
            w.grant_tech(A, TechKind::IronWorking);
            w.grant_tech(A, TechKind::BronzeWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                80,
            );
        };
        economy::collect_strategic_resources(w, A);
    });
    assert_eq!(balance(&sim, ResourceKind::Iron), (82, 82));
    set(&mut sim, city, Train(UnitKind::Swordsman));
    assert_eq!(balance(&sim, ResourceKind::Iron), (82, 62));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let iron = c6_sim::economy::stockpile::balances(sim.rules(), sim.state(), view.player())
        .into_iter()
        .find(|b| b.resource == ResourceKind::Iron)
        .unwrap();
    assert_eq!((iron.displayed, iron.capacity, iron.reserved), (60, 60, 20));
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(balance(&sim, ResourceKind::Iron), (80, 60));
}

#[test]
fn military_and_english_port_buildings_add_ten_capacity_each_while_operating() {
    use c6_rules::Leader;
    let r = stock_rules();
    for leader in [None, Some(Leader::Victoria), Some(Leader::EleanorEngland)] {
        let (sim, _) = setup(|w, city| {
            w.set_leader(A, leader);
            for key in [
                "stable",
                "armory",
                "military_academy",
                "lighthouse",
                "shipyard",
                "seaport",
            ] {
                w.add_city_building(
                    city,
                    r.buildings.iter().find(|b| b.key == key).unwrap().kind,
                );
            }
            w.pillage_building(city, BuildingKind::Lighthouse);
        });
        assert_eq!(
            c6_sim::economy::stockpile::capacity(
                sim.rules(),
                sim.state(),
                PlayerView::from_simulator(&sim, A).unwrap().player()
            ),
            if leader.is_some() { 100 } else { 80 }
        );
    }
}

#[test]
fn extraction_uses_xp2_rates_and_stacks_each_eligible_source_with_england_and_policies() {
    let r = stock_rules();
    for (resource, base, bonus) in [
        (ResourceKind::Horses, 2, 1),
        (ResourceKind::Iron, 2, 3),
        (ResourceKind::Coal, 3, 3),
        (ResourceKind::Niter, 2, 1),
        (ResourceKind::Aluminum, 2, 1),
        (ResourceKind::Oil, 3, 1),
        (ResourceKind::Uranium, 3, 0),
    ] {
        let def = r.resource(resource);
        let (sim, _) = setup(|w, city| {
            for x in [1, 2, 3] {
                w.set_resource(plot(x), resource);
            }
            w.set_improvement(plot(1), def.improvement);
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Campus,
                    plot: plot(3),
                },
            );
            let district = w.state().board().district(plot(3)).unwrap();
            w.set_district_pillaged(district, true);
            {
                if let Some(t) = def.reveal_tech {
                    w.grant_tech(A, t);
                }
            };
            economy::collect_strategic_resources(w, A);
            assert_eq!(
                w.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .strategic_amount(resource),
                base * 2
            );
            w.set_improvement_pillaged(plot(1), true);
            w.set_district_pillaged(district, false);
            {
                w.set_leader(A, Some(c6_rules::Leader::Victoria));
            };
            for key in ["equestrian_orders", "drill_manuals", "resource_management"] {
                {
                    w.add_active_policy(A, r.policies.iter().find(|p| p.key == key).unwrap().kind);
                };
            }
            economy::collect_strategic_resources(w, A);
        });
        assert_eq!(
            balance(&sim, resource).0,
            4 * base + 2 * bonus,
            "{}",
            def.key
        );
    }
}

#[test]
fn upgrade_requires_iron_for_each_member_of_the_formation() {
    use c6_rules::MilitaryFormation::*;
    let r = stock_rules();
    for (formation, amount) in [(Single, 20), (Corps, 40), (Army, 60)] {
        let (sim, (_, _, warrior)) = iron(amount);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        s.world_mut(&mut context)
            .set_unit_formation(warrior, formation);
        let plan = economy::actions::prepare_upgrade(r, &s, A, warrior).unwrap();
        assert_eq!(plan.resource, Some((ResourceKind::Iron, amount)));
        {
            s.world_mut(&mut context).change_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                -(1),
            )
        };
        assert!(economy::actions::prepare_upgrade(r, &s, A, warrior).is_err());
    }
}

#[path = "strategic.rs"]
mod strategic;

#[test]
fn keshig_requires_mongolian_unlock_stirrups_and_ten_horses_then_reserves_at_the_front() {
    let r = stock_rules();
    let k = r
        .units
        .iter()
        .find(|u| u.key == "mongolian_keshig")
        .unwrap()
        .kind;
    let item = Train(k);
    for (own, tech, horses, legal) in [
        (false, true, 10, false),
        (true, false, 10, false),
        (true, true, 9, false),
        (true, true, 10, true),
    ] {
        let (mut sim, city) = setup(|w, _| {
            if own {
                w.set_leader(A, Some(c6_rules::Leader::GenghisKhan));
                {
                    w.grant_unique_unit_index(A, k.index());
                };
            }
            if tech {
                {
                    w.grant_tech(A, TechKind::Stirrups);
                };
            }
            {
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Horses.index()) as u16),
                    horses,
                );
                w.set_gold(A, 100_000);
            };
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.iter_producible_items(city)
                .collect::<Vec<_>>()
                .contains(&item),
            legal
        );
        assert_eq!(
            v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
                .is_some(),
            legal
        );
        let cmd = Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        });
        assert_eq!(sim.execute(A, cmd).is_ok(), legal);
        if legal {
            assert_eq!(balance(&sim, ResourceKind::Horses), (10, 0));
            assert_eq!(credit(&mut sim, city, 100), None);
            assert_eq!(balance(&sim, ResourceKind::Horses), (0, 0));
        }
    }
}
