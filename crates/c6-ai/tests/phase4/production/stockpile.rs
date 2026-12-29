use super::*;
use c6_rules::{Device, WeaponProject};
use c6_sim::CityOrder;
use c6_sim::diplomacy::deals::Order::Offer;
use c6_state::diplomacy::{Payment, Terms};

fn iron(amount: i32) -> (Simulator, (CityId, CityId, UnitId)) {
    let ids = stock_rules().1;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 9);
        found(w, B, 17);
        w.set_met(A, B);
        let unit = spawn(w, A, ids.warrior, 3);
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(ids.iron_working);
        p.strategic_stock_mut()[ids.iron.index()] = amount;
        p.set_gold(100_000);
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
    let (r, ids) = stock_rules();
    let (mut sim, (city, other, warrior)) = iron(20);
    let item = Train(ids.swordsman);
    let offer = Command::Deal(Offer {
        to: B,
        terms: Terms {
            give: Payment {
                resources: vec![(ids.iron, 1)],
                ..Default::default()
            },
            ..Default::default()
        },
    });
    set(&mut sim, city, item);
    assert_eq!(balance(&sim, ids.iron), (20, 0));
    let before = sim.snapshot();
    for cmd in [
        Command::City(CityOrder::SetProduction { city: other, item }),
        Command::City(CityOrder::PurchaseGold { city, item }),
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
    assert_eq!(balance(&sim, ids.iron), (20, 20));
    economy::actions::prepare_upgrade(r, sim.state(), A, warrior).unwrap();
    sim.execute(A, offer).unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::PurchaseGold { city: other, item }),
    )
    .unwrap();
    assert_eq!(balance(&sim, ids.iron), (0, 0));
}

#[test]
fn pending_training_neither_holds_iron_nor_steals_it_on_promotion() {
    let ids = stock_rules().1;
    let (mut sim, (city, other, _)) = iron(20);
    let item = Train(ids.swordsman);
    set(&mut sim, city, Building(ids.monument));
    sim.execute(A, Command::City(CityOrder::QueueProduction { city, item }))
        .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::QueueProduction {
            city,
            item: Train(ids.builder),
        }),
    )
    .unwrap();
    assert_eq!(balance(&sim, ids.iron), (20, 20));
    set(&mut sim, other, item);
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].item,
        Train(ids.builder)
    );
    assert_eq!(balance(&sim, ids.iron), (20, 0));
}

#[test]
fn zero_credit_charges_again_until_invested_then_resumption_is_free() {
    let (r, ids) = stock_rules();
    let item = Train(ids.swordsman);
    for amount in [20, 40, 60] {
        let (mut sim, (city, _, _)) = iron(amount);
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 0), None);
        assert_eq!(balance(&sim, ids.iron), (amount - 20, amount - 20));
        assert_eq!(credit(&mut sim, city, 1), None);
        let remaining = (amount - 40).max(0);
        assert_eq!(balance(&sim, ids.iron), (remaining, remaining));
        set(&mut sim, city, Building(ids.monument));
        credit(&mut sim, city, 100);
        set(&mut sim, city, item);
        assert_eq!(work(&sim, city), (1, 0));
        if remaining == 0 {
            assert!(
                sim.execute(A, Command::City(CityOrder::PurchaseGold { city, item }))
                    .is_err()
            );
        }
        assert_eq!(
            credit(&mut sim, city, 100 * r.unit(ids.swordsman).cost - 1),
            Some(item)
        );
        assert_eq!(balance(&sim, ids.iron), (remaining, remaining));
    }
}

#[test]
fn reserved_uranium_survives_upkeep_and_plant_dispatch_then_pays_for_device() {
    let (r, ids) = stock_rules();
    for d in [Device::Nuclear, Device::Thermonuclear] {
        let def = r
            .projects
            .iter()
            .find(|p| p.weapon == Some(WeaponProject::Produce(d, ids.uranium)))
            .unwrap();
        let item = Project(def.kind);
        let (mut sim, city) = setup(|w, city| {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: ids.industrial_zone,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, ids.nuclear_plant);
            w.add_city_building(city, ids.factory);
            let robot = r
                .units
                .iter()
                .find(|u| u.key == "giant_death_robot")
                .unwrap();
            spawn(w, A, robot.kind, 4);
            w.edit_arsenal(A, |a| a.weapon_programs[d as usize] = true);
            let mut p = w.player_mut(A).unwrap();
            if let Some(t) = def.prereq_tech {
                p.insert_tech(t);
            }
            p.strategic_stock_mut()[ids.uranium.index()] = d.cost() + 1;
        });
        set(&mut sim, city, item);
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        economy::power::settle(r, &mut s.world_mut(&mut log), A);
        assert!(
            s.players()
                .get(A)
                .unwrap()
                .shortages
                .contains(ids.uranium.index())
        );
        let c = s.cities().get(city).unwrap();
        assert!(c.power_demand > 0);
        assert_eq!(c.power_supplied, 0);
        sim = Simulator::from_snapshot(s);
        assert_eq!(balance(&sim, ids.uranium), (d.cost(), 0));
        credit(&mut sim, city, 100);
        assert_eq!(balance(&sim, ids.uranium), (0, 0));
        assert_eq!(credit(&mut sim, city, def.cost * 100), Some(item));
        assert_eq!(
            sim.state().players().get(A).unwrap().arsenal.weapons[d as usize],
            1
        );
        assert_eq!(balance(&sim, ids.uranium), (0, 0));
    }
}

fn space_race(stage: u8) -> (Simulator, (CityId, CityId)) {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, A, 9);
        found(w, B, 17);
        for (city, x) in [(a, 3), (b, 10)] {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: ids.spaceport,
                    plot: plot(x),
                },
            );
        }
        let mut p = w.player_mut(A).unwrap();
        p.space_mut().space_stage = stage;
        p.strategic_stock_mut()[ids.aluminum.index()] = 30;
        for k in [
            ids.earth_satellite,
            ids.lagrange_laser,
            ids.terrestrial_laser,
        ] {
            p.insert_tech(r.project(k).prereq_tech.unwrap());
        }
        (a, b)
    })
}

#[test]
fn only_one_city_can_launch_the_satellite_but_ground_stations_can_run_in_parallel() {
    let ids = stock_rules().1;
    let (mut sim, (a, b)) = space_race(0);
    let item = Project(ids.earth_satellite);
    set(&mut sim, a, item);
    assert!(
        sim.execute(A, Command::City(CityOrder::SetProduction { city: b, item }))
            .is_err()
    );
    set(&mut sim, a, Building(ids.monument));
    set(&mut sim, b, item);
    let (mut sim, (a, b)) = space_race(4);
    for city in [a, b] {
        set(&mut sim, city, Project(ids.terrestrial_laser));
    }
}

#[test]
fn laser_uses_aluminum_on_start_and_rechecks_only_after_interruption() {
    let (r, ids) = stock_rules();
    let (mut sim, (city, _)) = space_race(4);
    let item = Project(ids.lagrange_laser);
    set(&mut sim, city, item);
    assert_eq!(balance(&sim, ids.aluminum), (30, 0));
    credit(&mut sim, city, 100);
    assert_eq!(balance(&sim, ids.aluminum), (0, 0));
    let mut interrupted = Simulator::from_snapshot(sim.snapshot());
    set(&mut interrupted, city, Project(ids.terrestrial_laser));
    assert!(
        interrupted
            .execute(A, Command::City(CityOrder::SetProduction { city, item }))
            .is_err()
    );
    sim.execute(
        A,
        Command::City(CityOrder::QueueProduction {
            city,
            item: Train(ids.builder),
        }),
    )
    .unwrap();
    assert_eq!(
        credit(&mut sim, city, r.project(ids.lagrange_laser).cost * 100),
        Some(item)
    );
    assert_eq!(
        sim.state().players().get(A).unwrap().space.lagrange_lasers,
        1
    );
    assert_eq!(balance(&sim, ids.aluminum), (0, 0));
}

#[test]
fn stockpile_limit_trims_only_free_stock_at_end_of_activation() {
    let (r, ids) = stock_rules();
    let (mut sim, city) = setup(|w, city| {
        w.add_city_building(city, ids.barracks);
        w.set_resource(plot(2), ids.iron);
        let mut p = w.player_mut(A).unwrap();
        p.set_current_tech(Some(ids.pottery));
        p.set_current_civic(Some(ids.c_code_of_laws));
        p.insert_tech(ids.iron_working);
        p.insert_tech(ids.bronze_working);
        p.strategic_stock_mut()[ids.iron.index()] = 80;
        economy::collect_strategic_resources(r, w, A);
    });
    assert_eq!(balance(&sim, ids.iron), (82, 82));
    set(&mut sim, city, Train(ids.swordsman));
    assert_eq!(balance(&sim, ids.iron), (82, 62));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let iron = view
        .strategic_balances()
        .into_iter()
        .find(|b| b.resource == ids.iron)
        .unwrap();
    assert_eq!((iron.displayed, iron.capacity, iron.reserved), (60, 60, 20));
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(balance(&sim, ids.iron), (80, 60));
}

#[test]
fn military_and_english_port_buildings_add_ten_capacity_each_while_operating() {
    use c6_rules::Leader;
    let (r, ids) = stock_rules();
    for leader in [None, Some(Leader::Victoria), Some(Leader::EleanorEngland)] {
        let (sim, _) = setup(|w, city| {
            w.player_mut(A).unwrap().set_leader(leader);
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
            w.pillage_building(city, ids.lighthouse);
        });
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .stockpile_capacity(),
            if leader.is_some() { 100 } else { 80 }
        );
    }
}

#[test]
fn extraction_uses_xp2_rates_and_stacks_each_eligible_source_with_england_and_policies() {
    let (r, ids) = stock_rules();
    for (resource, base, bonus) in [
        (ids.horses, 2, 1),
        (ids.iron, 2, 3),
        (ids.coal, 3, 3),
        (ids.niter, 2, 1),
        (ids.aluminum, 2, 1),
        (ids.oil, 3, 1),
        (ids.uranium, 3, 0),
    ] {
        let def = r.resource(resource);
        let (sim, _) = setup(|w, city| {
            for x in [1, 2, 3] {
                w.set_resource(plot(x), resource);
            }
            w.set_improvement(plot(1), def.improvement);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind: ids.campus,
                    plot: plot(3),
                },
            );
            let district = w.state().board().district(plot(3)).unwrap();
            w.edit_district(district, |d| d.pillaged = true);
            let mut p = w.player_mut(A).unwrap();
            if let Some(t) = def.reveal_tech {
                p.insert_tech(t);
            }
            economy::collect_strategic_resources(r, w, A);
            assert_eq!(
                w.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .strategic_amount(resource),
                base * 2
            );
            w.set_improvement_pillaged(plot(1), true);
            w.edit_district(district, |d| d.pillaged = false);
            let mut p = w.player_mut(A).unwrap();
            p.set_leader(Some(c6_rules::Leader::Victoria));
            for key in ["equestrian_orders", "drill_manuals", "resource_management"] {
                p.active_policies_mut()
                    .push(r.policies.iter().find(|p| p.key == key).unwrap().kind);
            }
            economy::collect_strategic_resources(r, w, A);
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
    let (r, ids) = stock_rules();
    for (formation, amount) in [(Single, 20), (Corps, 40), (Army, 60)] {
        let (sim, (_, _, warrior)) = iron(amount);
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        s.world_mut(&mut log)
            .edit_unit(warrior, |u| u.formation = formation);
        let plan = economy::actions::prepare_upgrade(r, &s, A, warrior).unwrap();
        assert_eq!(plan.resource, Some((ids.iron, amount)));
        s.world_mut(&mut log)
            .player_mut(A)
            .unwrap()
            .strategic_stock_mut()[ids.iron.index()] -= 1;
        assert!(economy::actions::prepare_upgrade(r, &s, A, warrior).is_err());
    }
}

#[path = "strategic.rs"]
mod strategic;

#[test]
fn keshig_requires_mongolian_unlock_stirrups_and_ten_horses_then_reserves_at_the_front() {
    let (r, i) = stock_rules();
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
            let mut p = w.player_mut(A).unwrap();
            if own {
                p.set_leader(Some(c6_rules::Leader::GenghisKhan));
                p.unique_units_mut().insert(k.index());
            }
            if tech {
                p.insert_tech(i.stirrups);
            }
            p.strategic_stock_mut()[i.horses.index()] = horses;
            p.set_gold(100_000);
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.producible_items(city).contains(&item), legal);
        assert_eq!(v.gold_purchase_cost(city, item).is_some(), legal);
        let cmd = Command::City(CityOrder::SetProduction { city, item });
        assert_eq!(sim.execute(A, cmd).is_ok(), legal);
        if legal {
            assert_eq!(balance(&sim, i.horses), (10, 0));
            assert_eq!(credit(&mut sim, city, 100), None);
            assert_eq!(balance(&sim, i.horses), (0, 0));
        }
    }
}
