use super::*;
use c6_core::RouteTier;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_sim::UnitOrder;
use c6_sim::state::{
    District, ProductionOrder,
    diplomacy::{Deal, Terms},
    espionage::{Assignment, Mission, Spy, Station},
};

fn queue(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item,
            cost: 100000,
            progress: 500,
            fraction: 0,
        })
    });
}

#[test]
fn blast_pillages_buildings_routes_and_defenses_and_destroys_unfinished_districts() {
    let (mut sim, (strike, city, center, campus, site)) = scenario(&[PlayerKind::Major; 2], |w| {
        let strike = silo(w);
        let city = found(w, B, 10);
        w.set_war(A, B, true);
        let center = w.state().board().district(plot(10)).unwrap();
        let template = *w.state().districts().get(center).unwrap();
        let campus = w.insert_district(District {
            kind: DistrictKind::Campus,
            plot: plot(9),
            ..template
        });
        w.add_city_building(city, BuildingKind::Library);
        let site = w.insert_district(District {
            kind: DistrictKind::Encampment,
            plot: plot(11),
            completed: false,
            ..template
        });
        queue(w, city, ProductionItem::Unit(UnitKind::Warrior));
        queue(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Encampment,
                plot: plot(11),
            },
        );
        w.edit_city(city, |c| {
            c.hp = 180;
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        w.set_route(plot(9), RouteTier::Railroad);
        (strike, city, center, campus, site)
    });
    launch(&mut sim, strike, false);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.hp, c.outer_hp), (0, 0));
    assert!(c.pillaged_buildings.contains(BuildingKind::Palace.index()));
    assert!(c.pillaged_buildings.contains(BuildingKind::Library.index()));
    assert!(c.queue.is_empty());
    assert_eq!(c.suspended.len(), 1);
    assert_eq!(c.suspended[0].item, ProductionItem::Unit(UnitKind::Warrior));
    assert_eq!(c.suspended[0].progress, 500);
    assert!(!c.worked_plots.contains(&plot(9)));
    for id in [center, campus] {
        let d = s.districts().get(id).unwrap();
        assert!(d.pillaged);
        assert_eq!((d.hp, d.outer_hp), (0, 0));
    }
    assert!(s.districts().get(site).is_none());
    assert_eq!(s.board().district(plot(11)), None);
    assert_eq!(s.board().route(plot(9)), RouteTier::None);
    assert!(s.board().is_route_pillaged(plot(9)));
    assert_eq!(s.board().route_tier(plot(9)), RouteTier::Railroad);
}

#[test]
fn blast_reaches_workers_outside_center_and_respects_resistance_and_existing_contamination() {
    for initial in [1, 3] {
        let (mut sim, (strike, city, robot, trader, faith)) =
            scenario(&[PlayerKind::Major; 2], |w| {
                let strike = silo(w);
                let city = found(w, B, 12);
                w.set_war(A, B, true);
                w.edit_city(city, |c| {
                    c.population = initial;
                    c.worked_plots = vec![plot(11)];
                });
                w.set_fallout(plot(9), 17);
                w.set_improvement(plot(11), c6_core::ImprovementKind::Farm);
                let robot = spawn(w, A, kind("giant_death_robot"), 10);
                let trader = spawn(w, B, UnitKind::Trader, 9);
                let faith = spawn(w, B, UnitKind::Missionary, 10);
                (strike, city, robot, trader, faith)
            });
        launch(&mut sim, strike, false);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.population, (initial - 1).max(1));
        assert_eq!(c.hp, 200);
        assert!(
            economy::citizens::managed_plots(sim.rules(), s, B, city)
                .unwrap()
                .iter()
                .any(|job| job.plot == plot(11) && job.yields.food == 200)
        );
        assert_eq!(s.fallout(plot(9)), 17);
        assert!(s.board().is_improvement_pillaged(plot(11)));
        assert_eq!(s.units().get(robot).unwrap().hp, 50);
        assert!(s.units().get(trader).is_none() && s.units().get(faith).is_none());
        launch(&mut sim, strike, false);
        assert!(sim.state().units().get(robot).is_none());
    }
}

#[test]
fn spies_at_ground_zero_die_or_return_to_friendly_capitals_and_travelers_are_unaffected() {
    let (mut sim, strike) = scenario(&[PlayerKind::Major; 3], |w| {
        let strike = silo(w);
        let city = found(w, B, 10);
        found(w, C, 17);
        w.set_war(A, B, true);
        w.add_deal(Deal {
            from: A,
            to: C,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Research),
                ..Default::default()
            },
            expires: 21,
            active: true,
        });
        for id in [A, B, C] {
            w.edit_spies(id, |roster| {
                for mission in [Mission::Counterspy, Mission::Travel] {
                    roster.push(Some(Spy {
                        station: Some(Station {
                            city,
                            owner: B,
                            assignment: Some(Assignment {
                                mission,
                                completes: 9,
                                siphon: 0,
                            }),
                        }),
                        ..Default::default()
                    }));
                }
            });
        }
        strike
    });
    launch(&mut sim, strike, false);
    for id in [A, B, C] {
        let p = sim.state().players().get(id).unwrap();
        assert_eq!(
            p.espionage.spies[1]
                .unwrap()
                .station
                .unwrap()
                .assignment
                .unwrap()
                .completes,
            9
        );
        if id == B {
            assert_eq!(p.espionage.spies[0], None);
            continue;
        }
        let location = p.espionage.spies[0].unwrap().station.unwrap();
        assert_eq!(location.city, p.capital);
        assert_eq!(location.assignment.unwrap().mission, Mission::Travel);
        assert_eq!(
            location.assignment.unwrap().completes,
            sim.state().turn() + 1
        );
    }
}

#[test]
fn contamination_clearing_spends_build_charges_on_foreign_centers_and_unowned_land() {
    let (mut sim, (builder, engineer, legion, missionary)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 12);
            let builder = spawn(w, A, UnitKind::Builder, 12);
            let engineer = spawn(w, A, UnitKind::MilitaryEngineer, 7);
            let legion = spawn(w, A, kind("roman_legion"), 8);
            let missionary = spawn(w, A, UnitKind::Missionary, 6);
            for x in [6, 7, 8, 12] {
                w.set_fallout(plot(x), 10);
            }
            w.edit_unit(builder, |u| u.charges = 1);
            (builder, engineer, legion, missionary)
        });
    let clean = |builder| {
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::CleanFallout,
        })
    };
    assert!(sim.execute(A, clean(missionary)).is_err());
    for unit in [builder, engineer, legion] {
        sim.execute(A, clean(unit)).unwrap();
    }
    let s = sim.state();
    assert!(s.units().get(builder).is_none());
    let e = s.units().get(engineer).unwrap();
    assert_eq!(e.charges, 1);
    assert!(e.movement.is_zero());
    let l = s.units().get(legion).unwrap();
    assert_eq!(l.charges, 0);
    assert!(!l.movement.is_zero());
    for x in [7, 8, 12] {
        assert_eq!(s.fallout(plot(x)), 0);
    }
    assert_eq!(s.fallout(plot(6)), 10);
}

#[test]
fn exposure_prevents_healing_and_applies_resistance_before_damage() {
    let (mut sim, (soldier, robot, doomed)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        queue(w, home, ProductionItem::Unit(UnitKind::Warrior));
        {
            w.edit_player(A, |p| {
                p.set_current_tech(Some(c6_core::TechKind::Rocketry));
                p.set_current_civic(Some(stock_rules().civics.last().unwrap().kind));
            });
        }
        // The round wraps through taxation before this fixture reads HP.
        w.edit_player(A, |player| player.set_gold(100000));
        let soldier = spawn(w, A, UnitKind::Warrior, 4);
        let robot = spawn(w, A, kind("giant_death_robot"), 5);
        let doomed = spawn(w, A, UnitKind::Builder, 6);
        for (unit, x, hp) in [(soldier, 4, 70), (robot, 5, 40), (doomed, 6, 50)] {
            w.edit_unit(unit, |u| u.hp = hp);
            w.set_fallout(plot(x), 10);
        }
        (soldier, robot, doomed)
    });
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    let units = sim.state().units();
    assert_eq!(units.get(soldier).unwrap().hp, 20);
    assert_eq!(units.get(robot).unwrap().hp, 40);
    assert!(units.get(doomed).is_none());
}
