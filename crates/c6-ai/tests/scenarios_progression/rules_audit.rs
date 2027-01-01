use super::*;
use c6_core::ImprovementKind as I;
use c6_rules::{Alliance, Era, Leader};

#[test]
fn mountain_jobs_and_terrace_adjacency_update_on_placement() {
    scenario(&[PlayerKind::Major], |w| {
        let r = w.rules();
        w.set_leader(A, Some(Leader::Pachacuti));
        let city = found(w, A, 5);
        w.set_terrain(plot(6), Terrain::Mountain, false);
        w.set_terrain(plot(7), Terrain::Grassland, true);
        w.claim_plot_for_city(city, plot(7));
        let jobs = economy::citizens::managed_plots(w.state(), A, city).unwrap();
        assert_eq!(
            jobs.iter()
                .find(|j| j.plot == plot(6))
                .unwrap()
                .yields
                .production,
            200
        );
        assert!(
            economy::construction::improvement_site(w.state(), A, plot(7), I::TerraceFarm).is_ok()
        );
        w.set_improvement(plot(7), I::TerraceFarm);
        assert_eq!(economy::plot_yields(w.state(), plot(6), Some(A)).food, 100);
        assert_eq!(economy::plot_yields(w.state(), plot(7), Some(A)).food, 400);
        for k in [I::TerraceFarm, I::Stepwell] {
            assert_eq!(r.improvement(k).housing_hundredths, 100);
            assert_eq!(r.improvement(k).yields.food, 100);
        }
        assert!(r.improvement(I::Stepwell).prevents_drought);
    });
}

#[test]
fn laurier_discounts_after_cards_and_doubles_extraction() {
    scenario(&[PlayerKind::Major], |w| {
        w.set_leader(A, Some(Leader::Laurier));
        let c = found(w, A, 5);
        w.set_terrain(plot(7), Terrain::Snow, true);
        assert_eq!(
            economy::plot_purchase_cost(w.state(), A, c, plot(7)),
            Some(2500)
        );
        w.set_active_policies(A, vec![PolicyKind::LandSurveyors]);
        assert_eq!(
            economy::plot_purchase_cost(w.state(), A, c, plot(7)),
            Some(2000)
        );
        w.set_terrain(plot(6), Terrain::Tundra, true);
        w.set_resource(plot(6), ResourceKind::Iron);
        w.grant_tech(A, TechKind::BronzeWorking);
        w.set_improvement(plot(6), I::Mine);
        economy::collect_strategic_resources(w, A);
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_stock[ResourceKind::Iron.index()],
            4
        );
        w.set_terrain(plot(6), Terrain::Snow, true);
        let hills = economy::plot_yields(w.state(), plot(6), Some(A));
        w.set_terrain(plot(6), Terrain::Snow, false);
        let flat = economy::plot_yields(w.state(), plot(6), Some(A));
        assert_eq!(hills.production - flat.production, 200);
    });
}

#[test]
fn strength_uses_enacted_cards_remaining_movement_levies_and_alliances() {
    scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
        ],
        |w| {
            let strength = |w: &WorldMut<'_>, u, x| {
                c6_sim::combat::evaluate_unit_strength(
                    w.state(),
                    u,
                    true,
                    AttackMode::Melee,
                    None,
                    plot(x),
                    plot(x + 1),
                )
            };
            let warrior = spawn(w, A, UnitKind::Warrior, 3);
            w.set_leader(A, Some(Leader::Gorgo));
            w.set_active_policies(A, vec![PolicyKind::Agoge]);
            assert_eq!(strength(w, warrior, 3), 21);
            let carolean = spawn(w, B, UnitKind::SwedenCarolean, 8);
            assert_eq!(strength(w, carolean, 8), 64);
            w.set_unit_movement(carolean, MovementPoints::ONE);
            assert_eq!(strength(w, carolean, 8), 58);
            let army = spawn(w, C, UnitKind::HungaryBlackArmy, 12);
            let levy = spawn(w, C, UnitKind::Warrior, 11);
            assert_eq!(strength(w, army, 12), 49);
            w.add_levy(c6_sim::state::diplomacy::Levy {
                city_state: PlayerId::new(3),
                commander: C,
                counter_active: true,
                expires: 30,
                units: vec![levy],
            });
            assert_eq!(strength(w, army, 12), 52);
            let huszar = spawn(w, C, UnitKind::HungaryHuszar, 18);
            pacts::agreement(w, C, A, Some(Alliance::Cultural));
            pacts::agreement(w, C, B, Some(Alliance::Economic));
            assert_eq!(strength(w, huszar, 18), 71);
        },
    );
}

#[test]
fn research_orders_accept_prerequisite_gaps_without_advertising_them() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 5);
        found(w, B, 18);
        w.set_era(A, Era::Classical);
        w.grant_tech(A, TechKind::Mining);
        c6_sim::progression::activate_era(w, A);
        assert_eq!(w.state().players().get(A).unwrap().era, Era::Ancient);
        assert!(c6_sim::progression::boost_civic(
            w,
            A,
            CivicKind::CulturalHegemony
        ));
        let p = w.state().players().get(A).unwrap();
        assert!(p.civic_boosts.contains(CivicKind::CulturalHegemony.index()));
        assert_eq!(
            p.civic_progress_precise(CivicKind::CulturalHegemony.index()),
            0
        );
    });
    let tech = TechKind::Writing;
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_available_techs()
            .any(|k| k == tech)
    );
    for (selection, mode) in [
        (
            c6_sim::ResearchSelection::Single(tech),
            c6_sim::ResearchMode::Append,
        ),
        (
            c6_sim::ResearchSelection::Path(vec![tech, tech]),
            c6_sim::ResearchMode::Exclusive,
        ),
    ] {
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::QueueTech { selection, mode }),
        )
        .unwrap();
    }
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .tech_queue()
            .eq([tech, tech])
    );
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::ChooseTech { tech }),
    )
    .unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().current_tech,
        Some(tech)
    );
}

#[test]
fn occupation_reopens_an_incident_cancelled_at_exactly_zero() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let city = found(w, B, 18);
        found(w, B, 10);
        w.set_met(A, B);
        w.transfer_city(city, A);
        w.add_grievances(A, B, 5);
        w.add_grievances(B, A, 5);
        let net = |w: &WorldMut<'_>| {
            w.state().diplomacy().get(A, B).grievances - w.state().diplomacy().get(B, A).grievances
        };
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 3);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 0);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 0);
    });
}

#[test]
fn occupation_after_decay_only_counts_when_an_incident_establishes_a_holder() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let capital = found(w, A, 3);
        found(w, A, 10);
        found(w, B, 18);
        w.set_met(A, B);
        w.transfer_city(capital, B);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(w.state().diplomacy().get(B, A).grievances, 0);
        w.add_grievances(A, B, 150);
        assert_eq!(w.state().diplomacy().get(A, B).grievances, 153);
    });
}

#[test]
fn robot_tags_distinguish_the_maya_and_gorgo() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 4);
        let robot = spawn(w, A, UnitKind::GiantDeathRobot, 6);
        let strength = |w: &WorldMut<'_>| {
            c6_sim::combat::evaluate_unit_strength(
                w.state(),
                robot,
                true,
                AttackMode::Melee,
                None,
                plot(6),
                plot(7),
            )
        };
        let base = strength(w);
        w.set_leader(A, Some(Leader::Gorgo));
        w.set_active_policies(A, vec![PolicyKind::Agoge]);
        assert_eq!(strength(w), base);
        w.set_leader(A, Some(Leader::LadySixSky));
        assert_eq!(strength(w), base + 5);
    });
}

#[test]
fn terrain_bonuses_follow_civic_and_world_era_changes() {
    scenario(&[PlayerKind::Major], |w| {
        found(w, A, 5);
        w.set_leader(A, Some(Leader::Laurier));
        w.set_terrain(plot(6), Terrain::Tundra, true);
        let farm = |w: &WorldMut<'_>| {
            economy::construction::improvement_site(w.state(), A, plot(6), I::Farm)
        };
        assert!(farm(w).is_err());
        w.grant_civic(A, CivicKind::CivilEngineering);
        assert!(farm(w).is_ok());
        w.set_leader(A, Some(Leader::Kupe));
        w.set_feature(plot(6), c6_rules::Feature::Woods);
        let production =
            |w: &WorldMut<'_>| economy::plot_yields(w.state(), plot(6), Some(A)).production;
        let ordinary = production(w);
        w.grant_civic(A, CivicKind::Mercantilism);
        assert_eq!(production(w), ordinary + 100);
        w.grant_civic(A, CivicKind::Conservation);
        assert_eq!(production(w), ordinary + 300);
        w.set_leader(A, Some(Leader::Pachacuti));
        w.set_terrain(plot(4), Terrain::Mountain, false);
        w.set_world_era(Era::Industrial);
        assert_eq!(
            economy::plot_yields(w.state(), plot(4), Some(A)).production,
            300
        );
    });
}

#[test]
fn suleiman_gets_sole_access_to_ibrahim_and_a_title_at_gunpowder() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::Suleiman));
        found(w, A, 5);
        found(w, B, 15);
        w.set_governor_titles(B, 1);
        let before = w.state().players().get(A).unwrap().governor_titles;
        w.set_current_tech(A, Some(TechKind::Gunpowder));
        assert_eq!(
            c6_sim::progression::credit_science(w, A, 1_000_000),
            Some(TechKind::Gunpowder)
        );
        assert_eq!(
            w.state().players().get(A).unwrap().governor_titles,
            before + 1
        );
    });
    for id in [A, B] {
        let p = sim.state().players().get(id).unwrap();
        let g = c6_rules::GovernorKind::Ibrahim;
        let assignment =
            c6_sim::diplomacy::loyalty::can_assign_governor(sim.state(), id, g, p.capital);
        assert!(assignment.is_err());
        assert_eq!(p.can_appoint_governor(g), id == A);
        let city = p.capital;
        let appoint =
            Command::Progression(c6_sim::ProgressionOrder::AppointGovernor { governor: g });
        if id == A {
            sim.execute(id, appoint).unwrap();
            assert!(
                c6_sim::diplomacy::loyalty::can_assign_governor(sim.state(), id, g, city).is_ok()
            );
        }
    }
}

#[test]
fn last_turn_land_contact_can_be_pursued_but_not_attacked_through_fog() {
    let (sim, (hunter, guard)) = scenario(
        &[PlayerKind::Major, PlayerKind::CityState, PlayerKind::Major],
        |w| {
            found(w, C, 22);
            found(w, A, 3);
            found(w, B, 16);
            w.set_met(A, B);
            w.set_war(A, B, true);
            w.set_active_player(B);
            let hunter = spawn(w, B, UnitKind::Horseman, 9);
            let guard = spawn(w, A, UnitKind::Warrior, 8);
            (hunter, guard)
        },
    );
    let mut state = sim.snapshot();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.observe_armies(B, &[guard], false);
    w.move_unit(hunter, plot(10));
    w.move_unit(guard, plot(7));
    w.observe_armies(B, &[], true);
    w.replace_unit_kind(guard, UnitKind::Swordsman);
    spawn(&mut w, C, UnitKind::Builder, 7);
    c6_sim::visibility::refresh_all(&mut w);
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(v.is_discovered(plot(7)) && !v.is_visible(plot(7)));
    assert!(!v.is_at_war(C));
    let contact = v.npc_threat(guard).unwrap();
    assert_eq!(contact.unit.kind, UnitKind::Warrior);
    assert!(contact.npc_escort_priority);
    assert!(c6_sim::visibility::recent_enemies(sim.state(), v.player()).any(|u| u.id == guard));
    assert!(v.visible_target(AttackMode::Melee, plot(7)).is_none());
    let mut q = v.spatial_queries(Default::default());
    let mut seen = false;
    q.pursuit_attacks(hunter, |c| seen |= c.unit == guard && c.plot == plot(7));
    assert!(seen);
}

#[test]
fn hoplite_checks_its_own_neighbors_and_longship_starts_on_coast() {
    scenario(&[PlayerKind::Major], |w| {
        let unit = spawn(w, A, UnitKind::GreekHoplite, 5);
        let attack = |w: &WorldMut<'_>| {
            c6_sim::combat::evaluate_unit_strength(
                w.state(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(5),
                plot(6),
            )
        };
        let base = attack(w);
        spawn(w, A, UnitKind::GreekHoplite, 7);
        assert_eq!(attack(w), base);
        spawn(w, A, UnitKind::GreekHoplite, 4);
        assert_eq!(attack(w), base + 10);
        for (x, terrain, moves) in [(10, Terrain::Coast, 4), (11, Terrain::Ocean, 3)] {
            w.set_terrain(plot(x), terrain, false);
            let ship = spawn(w, A, UnitKind::NorwegianLongship, x);
            assert_eq!(
                c6_sim::movement::max_movement(w.state(), ship),
                MovementPoints::from_whole(moves)
            );
        }
    });
}

#[test]
fn byzantine_holy_cities_tagma_and_hippodrome_grants() {
    use c6_sim::state::ProductionItem;
    scenario(&[PlayerKind::Major], |w| {
        w.set_leader(A, Some(Leader::BasilII));
        let city = found(w, A, 5);
        let unit = spawn(w, A, UnitKind::Warrior, 10);
        let attack = |w: &WorldMut<'_>| {
            c6_sim::combat::evaluate_unit_strength(
                w.state(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(10),
                plot(11),
            )
        };
        let base = attack(w);
        let faith = religion(w, A, city);
        w.set_religion(A, Some(faith));
        assert_eq!(attack(w), base + 3);
        spawn(w, A, UnitKind::ByzantineTagma, 12);
        assert_eq!(attack(w), base + 3);
        spawn(w, A, UnitKind::ByzantineTagma, 9);
        assert_eq!(attack(w), base + 7);
        w.grant_tech(A, TechKind::Wheel);
        w.claim_plot_for_city(city, plot(6));
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Hippodrome,
                plot: plot(6),
            },
        );
        economy::complete_item(w, city, ProductionItem::Building(BuildingKind::Arena));
        let s = w.state();
        let chariots: Vec<_> = s
            .units()
            .iter()
            .filter(|(_, u)| u.kind == UnitKind::HeavyChariot)
            .collect();
        assert_eq!(chariots.len(), 2);
        assert!(
            chariots
                .iter()
                .all(|(id, _)| s.unit_grants(*id).ignore_resource_maintenance)
        );
        assert!(chariots.iter().any(|(_, u)| u.plot == plot(6)));
    });
}

#[test]
fn varu_and_toa_penalties_stack_once_per_type_at_war() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let unit = spawn(w, A, UnitKind::Warrior, 8);
        let attack = |w: &WorldMut<'_>| {
            c6_sim::combat::evaluate_unit_strength(
                w.state(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(8),
                plot(9),
            )
        };
        let base = attack(w);
        spawn(w, B, UnitKind::IndianVaru, 7);
        spawn_at(w, B, UnitKind::IndianVaru, PlotId::new(2 * 24 + 8));
        assert_eq!(attack(w), base);
        w.set_war(A, B, true);
        assert_eq!(attack(w), base - 5);
        spawn_at(w, B, UnitKind::MaoriToa, PlotId::new(4 * 24 + 8));
        assert_eq!(attack(w), base - 10);
    });
}

#[test]
fn kupe_exchanges_voyage_income_for_capital_housing_and_amenities() {
    scenario(&[PlayerKind::Major], |w| {
        w.set_leader(A, Some(Leader::Kupe));
        let income = economy::treasury::income_with_production(w.state(), A, |_, _, _, _| {});
        assert_eq!((income.science, income.culture), (512, 512));
        let city = found(w, A, 5);
        let bonuses = |w: &WorldMut<'_>| {
            (
                economy::city_housing(w.state(), city),
                economy::city_net_amenities(w.state(), city),
            )
        };
        let (housing, amenities) = bonuses(w);
        w.set_leader(A, None);
        assert_eq!((housing - 3, amenities - 1), bonuses(w));
    });
}

#[test]
fn dharma_counts_actual_followers_and_grants_the_minority_belief() {
    use c6_core::BeliefId;
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        let foreign = found(w, B, 17);
        let first = religion(w, A, city);
        let second = religion(w, B, foreign);
        w.set_religion_belief(
            second,
            c6_rules::BeliefKind::Follower,
            Some(BeliefId::ChoralMusic),
        );
        w.set_city_population(city, 10);
        w.add_city_religion_pressure(city, first, 1000);
        w.add_city_religion_pressure(city, second, 500);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.majority_religion(), Some(first));
        assert!(c.followers(second) > 0);
        let amenities = economy::city_net_amenities(w.state(), city);
        let shrine = |w: &WorldMut<'_>| {
            economy::building_output_before_happiness(w.state(), city, BuildingKind::Shrine)
                .unwrap()
                .culture
        };
        let ordinary = shrine(w);
        for leader in [Leader::Chandragupta, Leader::Gandhi] {
            w.set_leader(A, Some(leader));
            assert_eq!(economy::city_net_amenities(w.state(), city), amenities + 2);
            assert_eq!(shrine(w), ordinary + 200);
            assert_eq!(
                economy::building_output_before_happiness(w.state(), city, BuildingKind::Temple)
                    .unwrap()
                    .culture,
                400
            );
        }
        // The preview and completed building both get the same single change.
        let expected = economy::building_output(w.state(), city, BuildingKind::Shrine)
            .unwrap()
            .culture;
        let before = economy::city_yields(w.state(), city).culture;
        w.add_city_building(city, BuildingKind::Shrine);
        assert_eq!(
            economy::city_yields(w.state(), city).culture - before,
            expected
        );
        w.set_leader(A, None);
        assert_eq!(shrine(w), ordinary);
    });
}

#[test]
fn historical_agenda_accelerates_the_holders_grievance_decay() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 18);
        w.set_leader(B, Some(Leader::Alexander));
        w.set_met(A, B);
        w.add_grievances(A, B, 40);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(w.state().diplomacy().get(A, B).grievances, 20);
    });
}

// Windows 55, 899825. A Battering Ram cannot be captured. The victory
// spreads religion around the Cavalry's original plot before it advances.
#[test]
fn byzantine_cavalry_spreads_religion_when_destroying_support() {
    let (mut sim, (city, faith, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::BasilII));
        let city = found(w, A, 5);
        let faith = religion(w, A, city);
        w.set_religion(A, Some(faith));
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::BatteringRam, 12);
        (city, faith, spawn(w, A, UnitKind::Cavalry, 11))
    });
    let pressure = |s: &GameState| s.cities().get(city).unwrap().pressure_q8(faith);
    let before = pressure(sim.state());
    let plan =
        c6_sim::combat::prepare_unit_attack(sim.state(), A, attacker, AttackMode::Melee, plot(12))
            .unwrap();
    c6_sim::combat::apply_unit_attack(&mut sim.world_mut(), plan);
    assert_eq!(sim.state().units().get(attacker).unwrap().plot, plot(12));
    assert_eq!(pressure(sim.state()) - before, 250 * 256);
}
