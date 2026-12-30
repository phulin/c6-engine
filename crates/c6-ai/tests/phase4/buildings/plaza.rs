use super::*;
use c6_core::{DistrictKind, ImprovementKind, UnitKind};
use c6_rules::{Channel, GovernorKind, Leader, TargetKind};
use c6_sim::{
    DiplomacyOrder,
    modifiers::{self, EvalContext},
};

fn plaza(w: &mut WorldMut<'_>, city: CityId, x: u32) {
    let kind = stock_rules().building(building("gov_tall")).district;
    complete(
        w,
        city,
        District {
            kind,
            plot: plot(x),
        },
    );
}

#[test]
fn plaza_titles_are_permanent_and_alternative_prerequisites_must_operate() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let other = found(w, A, 10);
        found(w, B, 19);
        let eligible = |w: &WorldMut<'_>, key: &str| {
            economy::can_produce(r, w.state(), city, Building(building(key))).is_ok()
        };
        let titles = |w: &WorldMut<'_>| w.state().players().get(A).unwrap().governor_titles;
        let loyalty = |w: &WorldMut<'_>| {
            modifiers::sum_i32(
                r,
                w.state(),
                TargetKind::City,
                Channel::LoyaltyPerTurn,
                &EvalContext::for_city(A, city),
            )
        };
        let base = loyalty(w);
        let prior = titles(w);
        plaza(w, city, 4);
        assert_eq!(loyalty(w), base + 8);
        assert_eq!(titles(w), prior + 1);
        assert!(!eligible(w, "gov_wide"));
        let tier = |w: &mut WorldMut<'_>, n| {
            w.player_mut(A)
                .unwrap()
                .set_government(r.governments.iter().find(|g| g.tier == n).unwrap().kind)
        };
        tier(w, 1);
        assert!(eligible(w, "gov_tall") && eligible(w, "gov_wide"));
        let hall = building("gov_wide");
        complete(w, city, Building(hall));
        assert_eq!(titles(w), prior + 2);
        assert!(!eligible(w, "gov_conquest") && !eligible(w, "gov_faith"));
        tier(w, 2);
        assert!(eligible(w, "gov_faith"));
        w.pillage_building(city, hall);
        assert!(!eligible(w, "gov_faith") && !eligible(w, "gov_tall"));
        complete(w, city, RepairBuilding(hall));
        assert_eq!(titles(w), prior + 2);
        assert!(eligible(w, "gov_citystates"));
        let library = building("queens_bibliotheque");
        w.player_mut(A)
            .unwrap()
            .unique_buildings
            .insert(library.index());
        assert!(eligible(w, "queens_bibliotheque"));
        complete(w, city, Building(library));
        assert!(!eligible(w, "gov_spies") && !eligible(w, "gov_science"));
        tier(w, 3);
        assert!(eligible(w, "gov_science"));
        complete(w, city, Building(building("gov_culture")));
        assert!(!eligible(w, "gov_military"));
        assert_eq!(titles(w), prior + 4);
        // Rebuilding a lost district and a previously built hall grants no new title.
        let id = w.state().board().district(plot(4)).unwrap();
        w.remove_district(id);
        plaza(w, other, 11);
        complete(w, other, Building(hall));
        assert_eq!(titles(w), prior + 4);
    });
}

#[test]
fn audience_chamber_tracks_established_governors_in_other_cities() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let city = found(w, A, 10);
        found(w, B, 19);
        let values = |w: &WorldMut<'_>| {
            (
                economy::city_housing(r, w.state(), city),
                economy::city_net_amenities(r, w.state(), city),
                modifiers::sum_i32(
                    r,
                    w.state(),
                    TargetKind::City,
                    Channel::LoyaltyPerTurn,
                    &EvalContext::for_city(A, city),
                ),
            )
        };
        let (h, a, l) = values(w);
        let chamber = building("gov_tall");
        w.add_city_building(home, chamber);
        assert_eq!(values(w), (h, a, l - 2));
        w.assign_governor(A, GovernorKind::Pingala, city);
        for _ in 0..GovernorKind::Pingala.turns_to_establish() {
            assert_eq!(values(w), (h, a, l - 2));
            w.advance_governors(A);
        }
        assert_eq!(values(w), (h + 4, a + 2, l));
        w.pillage_building(home, chamber);
        assert_eq!(values(w), (h, a, l));
        complete(w, home, RepairBuilding(chamber));
        w.unassign_governor(A, city);
        assert_eq!(values(w), (h, a, l - 2));
    });
}

#[test]
fn ancestral_hall_grants_builders_empire_wide_but_accelerates_only_local_settlers() {
    let (mut sim, (home, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let city = found(w, A, 7);
        found(w, B, 21);
        let hall = building("gov_wide");
        complete(w, home, Building(hall));
        found(w, A, 12);
        w.pillage_building(home, hall);
        found(w, A, 17);
        complete(w, home, RepairBuilding(hall));
        assert_eq!(
            w.state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == UnitKind::Builder)
                .map(|(_, u)| u.plot)
                .collect::<Vec<_>>(),
            [plot(12)]
        );
        for id in [home, city] {
            w.edit_city(id, |c| c.population = 3);
        }
        (home, city)
    });
    for city in [home, other] {
        sim.trace_decision(
            A,
            Command::City(CityOrder::SetProduction {
                city,
                item: Unit(UnitKind::Settler),
            }),
        )
        .unwrap();
    }
    for damaged in [false, true] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if damaged {
            w.pillage_building(home, building("gov_wide"));
        }
        for city in [home, other] {
            economy::credit_production(&mut w, city, 1000);
            let progress = w
                .state()
                .cities()
                .get(city)
                .unwrap()
                .active_order()
                .unwrap()
                .progress;
            assert_eq!(progress, if city == home && !damaged { 1500 } else { 1000 });
        }
    }
}

#[test]
fn warlords_throne_uses_the_latest_occupation_inclusive_through_five_turns() {
    let r = stock_rules();
    let (mut sim, (home, city, u)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_turn(8);
        let home = found(w, A, 2);
        found(w, B, 19);
        let city = found(w, B, 8);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (home, city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, u, 8);
    sim.trace_decision(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(
        w.state().players().get(A).unwrap().city_captured_turn,
        Some(8)
    );
    let bonus = |w: &WorldMut<'_>| {
        modifiers::sum_yields(
            r,
            w.state(),
            TargetKind::City,
            Channel::LocalYieldPercent,
            &EvalContext::for_city(A, city),
        )
        .production
    };
    assert_eq!(bonus(&w), 0);
    let throne = building("gov_conquest");
    w.add_city_building(home, throne);
    assert_eq!(bonus(&w), 20);
    w.set_turn(13);
    assert_eq!(bonus(&w), 20);
    w.pillage_building(home, throne);
    assert_eq!(bonus(&w), 0);
    w.add_city_building(home, throne);
    w.set_turn(14);
    assert_eq!(bonus(&w), 0);
}

#[test]
fn foreign_ministry_supports_suzerain_units_before_and_after_levy() {
    let r = stock_rules();
    for active in [false, true] {
        let (mut sim, u) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                let home = found(w, A, 2);
                found(w, B, 10);
                found(w, C, 19);
                w.set_met(A, C);
                w.add_envoys(A, C, 3);
                w.player_mut(A).unwrap().set_gold(20000);
                let ministry = building("gov_citystates");
                w.add_city_building(home, ministry);
                if !active {
                    w.pillage_building(home, ministry);
                }
                spawn(w, C, UnitKind::Warrior, 18)
            },
        );
        assert_eq!(
            modifiers::sum_i32(
                r,
                sim.state(),
                TargetKind::Player,
                Channel::DiplomaticFavor,
                &EvalContext::for_player(A)
            ),
            if active { 3 } else { 0 }
        );
        assert_eq!(
            PlayerView::from_simulator(&sim, A).unwrap().levy_cost(C),
            Some(if active { 2000 } else { 4000 })
        );
        let strength = |sim: &Simulator, u| {
            c6_sim::combat::evaluate_unit_strength(
                sim.world(),
                u,
                true,
                AttackMode::Melee,
                None,
                plot(18),
                plot(17),
            )
        };
        let expected = if active { 24 } else { 20 };
        assert_eq!(strength(&sim, u), expected);
        sim.trace_decision(
            A,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
        )
        .unwrap();
        assert!(sim.state().units().get(u).is_none());
        assert_eq!(
            strength(&sim, sim.state().diplomacy().levies()[0].units[0]),
            expected
        );
    }
}

#[test]
fn chapel_faith_counts_distinct_positive_plunder_types_and_ignores_raid_scaling() {
    let r = stock_rules();
    let raid = r.policies.iter().find(|p| p.key == "raid").unwrap().kind;
    for (imp, harald, expected) in [
        (Some(ImprovementKind::Mine), false, 15),
        (Some(ImprovementKind::Mine), true, 30),
        (Some(ImprovementKind::Fort), false, 0),
        (None, false, 30),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let enemy = found(w, B, 10);
            w.set_war(A, B, true);
            if harald {
                w.player_mut(A).unwrap().leader = Some(Leader::Harald);
            }
            if let Some(k) = imp {
                w.set_improvement(plot(9), k);
            } else {
                complete(
                    w,
                    enemy,
                    District {
                        kind: DistrictKind::Campus,
                        plot: plot(9),
                    },
                );
            }
            w.add_city_building(home, building("gov_faith"));
            w.player_mut(A).unwrap().active_policies_mut().push(raid);
            spawn(w, A, UnitKind::Warrior, 9)
        });
        let before = sim.state().players().get(A).unwrap().faith;
        sim.trace_decision(A, Command::Combat(CombatOrder::Pillage { unit }))
            .unwrap();
        assert_eq!(
            sim.state().players().get(A).unwrap().faith - before,
            expected * 100
        );
    }
}

#[test]
fn war_department_heals_the_surviving_unit_on_a_kill() {
    for (active, hp) in [(false, 55), (true, 75)] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            let war = building("gov_military");
            w.add_city_building(home, war);
            if !active {
                w.pillage_building(home, war);
            }
            let victim = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(victim, |u| u.hp = 1);
            let unit = spawn(w, A, UnitKind::Archer, 7);
            w.edit_unit(unit, |u| u.hp = 55);
            unit
        });
        sim.trace_decision(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                plot: plot(8),
                mode: AttackMode::Ranged,
            }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(unit).unwrap().hp, hp);
    }
}

fn project_command(unit: UnitId) -> Command {
    Command::Unit(UnitOrder::ProjectProduction { unit })
}
fn research() -> ProductionItem {
    ProductionItem::Project(
        stock_rules()
            .projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    )
}
fn royal(leader: Option<Leader>, kind: UnitKind) -> (Simulator, CityId, CityId, UnitId) {
    let r = stock_rules();
    let (mut sim, (home, city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A).unwrap().leader = leader;
        let home = found(w, A, 2);
        let city = found(w, A, 9);
        found(w, B, 19);
        w.add_city_building(home, building("gov_science"));
        let district = r
            .leader(leader)
            .map_or(DistrictKind::Campus, |l| l.district(DistrictKind::Campus));
        if district != DistrictKind::Campus {
            w.player_mut(A)
                .unwrap()
                .unique_districts
                .insert(district.index());
        }
        complete(
            w,
            city,
            District {
                kind: district,
                plot: plot(10),
            },
        );
        let unit = spawn(w, A, kind, 10);
        (home, city, unit)
    });
    sim.trace_decision(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: research(),
        }),
    )
    .unwrap();
    (sim, home, city, unit)
}

#[test]
fn royal_society_spends_every_charge_with_live_q8_cost_and_city_scoped_cooldown() {
    let r = stock_rules();
    for (leader, kind) in [
        (None, UnitKind::Builder),
        (Some(Leader::Seondeok), UnitKind::MilitaryEngineer),
    ] {
        let (sim, _, city, unit) = royal(leader, kind);
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .player_mut(A)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::Writing.index());
        let c = s.cities().get(city).unwrap();
        let price = economy::city_production_cost_hundredths(r, &s, c, research()) / 100;
        let charges = i32::from(s.units().get(unit).unwrap().charges);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(view.can_contribute_project_production(unit));
        assert!(!view.can_contribute_district_production(unit));
        sim.trace_decision(A, project_command(unit)).unwrap();
        assert!(sim.state().units().get(unit).is_none());
        let c = sim.state().cities().get(city).unwrap();
        let o = c.active_order().unwrap();
        assert_eq!(
            o.progress * 64 + i32::from(o.fraction),
            price * 256 * 2 * charges / 100 * 25
        );
        assert!(c.used_project_charge);
        let mut s: GameState =
            bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
        let next = spawn(
            &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
            A,
            UnitKind::Builder,
            10,
        );
        let sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        assert!(sim.validate(A, &project_command(next)).is_err());
        let mut s = sim.snapshot();
        economy::settle_city_activation(
            &mut s.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
            city,
        );
        let sim = Simulator::from_snapshot(s);
        assert!(sim.validate(A, &project_command(next)).is_ok());
    }
}

#[test]
fn royal_society_requires_a_matching_site_an_operating_building_and_actual_build_charges() {
    let (sim, home, _, unit) = royal(None, UnitKind::Builder);
    for case in 0..5 {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        match case {
            0 => w.pillage_building(home, building("gov_science")),
            1 => w.edit_unit(unit, |u| u.charges = 0),
            2 => w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO),
            3 => w.edit_unit(unit, |u| u.kind = UnitKind::Warrior),
            _ => w.move_unit(unit, plot(9)),
        }
        let mut sim = Simulator::from_snapshot(s);
        let prior = sim.snapshot();
        assert!(
            !PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_contribute_project_production(unit)
        );
        assert!(sim.trace_decision(A, project_command(unit)).is_err());
        assert_eq!(&prior, sim.state());
    }
}

#[test]
fn royal_society_completes_immediately_with_no_new_overflow() {
    let (sim, _, city, unit) = royal(None, UnitKind::Builder);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(city, |c| {
            c.queue[0].progress = c.queue[0].cost - 1;
        });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let report = sim.trace_decision(A, project_command(unit)).unwrap();
    assert!(report.contains(&c6_sim::Observation::ProductionCompleted {
        city,
        item: research()
    }));
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.used_project_charge && c.active_order().is_none());
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
}

#[test]
fn toa_charge_can_fund_research_but_park_and_spread_charges_cannot() {
    let r = stock_rules();
    let toa = r
        .leader(Some(Leader::Kupe))
        .unwrap()
        .unit(UnitKind::Swordsman);
    let mountie = r
        .units
        .iter()
        .find(|u| u.key == "canada_mountie")
        .unwrap()
        .kind;
    assert_eq!(r.units.iter().filter(|d| d.build_charges).count(), 5);
    for kind in [toa, mountie, UnitKind::Missionary, UnitKind::Naturalist] {
        let (mut sim, _, city, unit) = royal(None, kind);
        let charges = sim.state().units().get(unit).unwrap().charges;
        assert_ne!(charges, 0);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_contribute_project_production(unit),
            kind == toa
        );
        assert_eq!(
            sim.trace_decision(A, project_command(unit)).is_ok(),
            kind == toa
        );
        if kind == toa {
            assert!(sim.state().units().get(unit).is_none());
            assert!(sim.state().cities().get(city).unwrap().used_project_charge);
        }
    }
}
