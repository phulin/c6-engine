use super::*;

fn trigger(sim: &mut Simulator, id: UnitId) {
    sim.execute(
        A,
        Command::Unit(UnitOrder::ActivateGreatPerson { unit: id }),
    )
    .unwrap();
}

#[test]
fn zhang_grants_only_the_already_triggered_eurekas() {
    let (_, ids) = stock_rules();
    let (mut sim, _, gp) = setup("zhang_heng", Some(DistrictRole::Campus), |w, _| {
        w.player_mut(A)
            .unwrap()
            .trigger_boost(c6_rules::boosts::Reward::Eureka(ids.mathematics));
    });
    activate(&mut sim, gp);
    let p = sim.state().players().get(A).unwrap();
    assert!(p.has_tech(ids.mathematics));
    for tech in [ids.celestial_navigation, ids.engineering] {
        assert!(!p.has_tech(tech));
        assert!(p.tech_boosts.contains(tech.index()));
    }
}

#[test]
fn campus_grants_affect_local_growth_and_existing_cities() {
    let (r, _) = stock_rules();
    let (mut sim, city, gp) = setup("ibn_khaldun", Some(DistrictRole::Campus), |w, _| {
        found(w, A, 8);
    });
    let housing = economy::city_housing(r, sim.state(), city);
    let amenities = economy::city_net_amenities(r, sim.state(), city);
    activate(&mut sim, gp);
    let sim = restore(&sim, A);
    let s = sim.state();
    assert_eq!(economy::city_housing(r, s, city), housing + 2);
    assert_eq!(economy::city_net_amenities(r, s, city), amenities + 1);
    for (_, c) in s.cities().iter() {
        assert_eq!(c.engineers.happiness_yields, c.owner == A);
    }
}

#[test]
fn tange_uses_current_adjacency_of_districts_existing_at_activation() {
    let (r, _) = stock_rules();
    let (mut sim, _, gp) = setup("kenzo_tange", Some(DistrictRole::Campus), |w, _| {
        w.set_terrain(plot(4), Terrain::Mountain, false)
    });
    let tourism = |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
    let before = tourism(sim.state());
    activate(&mut sim, gp);
    assert_eq!(tourism(sim.state()), before + 1);
    let mut s = restore(&sim, A).snapshot();
    s.world_mut(&mut DeltaLog::new())
        .set_terrain(plot(4), Terrain::Grassland, false);
    assert_eq!(tourism(&s), before);
}

#[test]
fn shah_spends_whole_pairs_of_gold_on_current_wonder() {
    let (r, _) = stock_rules();
    let def = r
        .wonders
        .iter()
        .find(|w| w.key == "hanging_gardens")
        .unwrap();
    let (mut sim, city, gp) = setup("shah_jahan", None, |w, _| {
        w.set_river(plot(3), c6_core::Direction::East);
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(def.prereq_tech.unwrap());
        p.set_gold(10150);
    });
    let item = ProductionItem::Wonder {
        kind: def.kind,
        plot: plot(3),
    };
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    activate(&mut sim, gp);
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].progress,
        5000
    );
    assert_eq!(sim.state().players().get(A).unwrap().gold, 150);
}

#[test]
fn generals_use_the_encampment_and_vacant_tile_respectively() {
    let (r, _) = stock_rules();
    let (mut sim, _, gp) = setup("trung_trac", Some(DistrictRole::Encampment), |_, _| {});
    activate(&mut sim, gp);
    assert_eq!(
        modifiers::sum_i32(
            r,
            sim.state(),
            c6_rules::TargetKind::Player,
            Channel::WearinessPercent,
            &modifiers::EvalContext::for_player(A)
        ),
        -25
    );
    let (mut sim, _, gp) = setup("dandara", None, |_, _| {});
    trigger(&mut sim, gp);
    let s = sim.state();
    assert_eq!(s.units().get(gp).unwrap().charges, 1);
    let (_, monk) = s
        .units()
        .iter()
        .find(|(_, u)| r.unit(u.kind).promotion_class == c6_rules::UnitClass::Monk)
        .unwrap();
    assert_eq!(monk.xp, monk.xp_for_next_level());
}

#[test]
fn hanno_falls_back_to_the_galley_and_keeps_the_direct_movement_modifier() {
    let (r, ids) = stock_rules();
    let (mut sim, _, gp) = setup("hanno_the_navigator", Some(DistrictRole::Harbor), |w, _| {
        w.set_terrain(plot(3), Terrain::Coast, false)
    });
    activate(&mut sim, gp);
    let sim = restore(&sim, A);
    let (id, ship) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == ids.galley)
        .unwrap();
    assert_eq!(ship.plot, plot(3));
    assert_eq!(sim.state().unit_grants(id).sea_movement, 2);
    assert_eq!(
        c6_sim::movement::max_movement(r, sim.state(), id),
        MovementPoints::from_whole(r.unit(ship.kind).base_movement as u32 + 2)
    );
}

fn visit(name: &str, war: bool) -> (Simulator, UnitId) {
    let (r, ids) = stock_rules();
    let (sim, _, gp) = setup(name, None, |w, _| {
        let other = w.state().players().get(B).unwrap().capital;
        economy::complete_item(
            r,
            w,
            &SimRuntime::rebuild(w.state()),
            other,
            ProductionItem::District {
                kind: ids.campus,
                plot: plot(14),
            },
        );
        if war {
            w.set_war(A, B, true);
        }
    });
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_activate_great_person(gp)
    );
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new()).move_unit(gp, plot(14));
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        gp,
    )
}

#[test]
fn mead_requires_peace_while_tupac_requires_war() {
    for (name, war) in [("margaret_mead", false), ("tupac_amaru", true)] {
        let (sim, gp) = visit(name, !war);
        assert!(
            !PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_activate_great_person(gp)
        );
        let (mut sim, gp) = visit(name, war);
        activate(&mut sim, gp);
        let s = sim.state();
        let p = s.players().get(A).unwrap();
        if war {
            assert_eq!(p.units.len(), 1);
            let u = s.units().get(p.units[0]).unwrap();
            assert_eq!((u.kind, u.plot), (stock_rules().1.musketman, plot(14)));
        } else {
            assert_eq!((p.science_overflow, p.culture_overflow), (100000, 100000));
        }
    }
}

fn minor(name: &str, envoys: u16) -> (Simulator, CityId, UnitId) {
    let (r, _) = stock_rules();
    let (person, def) = individuals().find(|(_, d)| d.key == name).unwrap();
    let class = def.class;
    let (mut sim, city) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let capital = found(w, A, 2);
            found(w, B, 15);
            let city = found(w, C, 8);
            w.set_met(A, C);
            w.set_met(B, C);
            w.add_envoys(B, C, 4);
            w.add_envoys(A, C, envoys);
            let role = if class == G::Admiral {
                w.set_terrain(plot(3), Terrain::Coast, false);
                w.set_terrain(plot(7), Terrain::Coast, false);
                DistrictRole::Harbor
            } else {
                DistrictRole::CommercialHub
            };
            let kind = r
                .districts
                .iter()
                .find(|d| d.role == role && d.replaces.is_none())
                .unwrap()
                .kind;
            economy::complete_item(
                r,
                w,
                &SimRuntime::rebuild(w.state()),
                capital,
                ProductionItem::District {
                    kind,
                    plot: plot(3),
                },
            );
            great_people::initialize(r, w);
            w.edit_great_people(|gp| gp.current[class as usize].as_mut().unwrap().person = person);
            let points = w.state().great_people().offer(class).unwrap().cost;
            w.change_person_points(A, class, points * 100);
            city
        },
    );
    perform(&mut sim, A, Recruit(person));
    let mut s = sim.snapshot();
    let gp = *s.players().get(A).unwrap().units.last().unwrap();
    let target = if name == "ibn_fadlan" { 3 } else { 7 };
    s.world_mut(&mut DeltaLog::new())
        .move_unit(gp, plot(target));
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        city,
        gp,
    )
}

#[test]
fn minor_delegations_use_free_tokens_and_direct_assignment_separately() {
    for (name, expected, rival) in [("zhou_daguan", 3, 4), ("matthew_perry", 5, 0)] {
        let (mut sim, _, gp) = minor(name, 0);
        activate(&mut sim, gp);
        assert_eq!(sim.state().effective_envoys(A, C), expected);
        assert_eq!(sim.state().effective_envoys(B, C), rival);
    }
}

#[test]
fn raffles_requires_suzerainty_and_preserves_the_gifted_population() {
    let (sim, _, gp) = minor("stamford_raffles", 4);
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_activate_great_person(gp)
    );
    let (mut sim, city, gp) = minor("stamford_raffles", 5);
    let pop = sim.state().cities().get(city).unwrap().population;
    activate(&mut sim, gp);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.military_loyalty, c.population), (A, 10, pop));
    assert!(!sim.state().players().get(C).unwrap().alive);
}

#[test]
fn fadlan_grants_faith_only_for_outgoing_minor_routes() {
    let (mut sim, city, gp) = minor("ibn_fadlan", 0);
    let r = stock_rules().0;
    let faith = |s: &GameState| {
        let from = s.players().get(A).unwrap().capital;
        [city, s.players().get(B).unwrap().capital]
            .map(|to| economy::trade::route_yields(r, s, from, to).faith)
    };
    let before = faith(sim.state());
    activate(&mut sim, gp);
    let after = faith(sim.state());
    assert_eq!([after[0] - before[0], after[1] - before[1]], [200, 0]);
}

#[test]
fn perry_makes_peace_before_taking_suzerainty() {
    let (sim, _, gp) = minor("matthew_perry", 0);
    let mut state = sim.snapshot();
    state.world_mut(&mut DeltaLog::new()).set_war(A, C, true);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    activate(&mut sim, gp);
    assert!(!sim.state().is_at_war(A, C));
    assert_eq!(sim.state().suzerain(C), Some(A));
    assert_eq!(sim.state().effective_envoys(B, C), 0);
}

#[test]
fn raffles_gift_preserves_fractional_loyalty() {
    let (sim, city, gp) = minor("stamford_raffles", 5);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .edit_city(city, |c| c.set_loyalty_q8(18532));
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    activate(&mut sim, gp);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        (c.owner, c.loyalty_q8(), c.military_loyalty),
        (A, 18532, 10)
    );
    assert!(!sim.state().players().get(C).unwrap().alive);
}

#[test]
fn perry_records_a_truce_even_with_a_peaceful_city_state() {
    let (mut sim, _, gp) = minor("matthew_perry", 0);
    let turn = sim.state().turn();
    activate(&mut sim, gp);
    assert_eq!(sim.state().diplomacy().get(A, C).peace_until, turn + 10);
    assert_eq!(sim.state().suzerain(C), Some(A));
}

#[test]
fn perry_cannot_force_peace_with_an_enemy_patron_but_can_reverse_an_inherited_war() {
    use c6_state::diplomacy::WarCause::Suzerain;
    for blocked in [false, true] {
        let (sim, _, gp) = minor("matthew_perry", 0);
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        // An earlier direct attack on the only known minor prevents
        // CanGiveTokensToAnyPlayer, even after the minor joins its patron.
        if blocked {
            w.set_war(A, C, true);
        }
        w.set_war(A, B, true);
        w.begin_war(C, A, Suzerain(B));
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let mut resumed = restore(&sim, A);
        let cmd = Command::Unit(UnitOrder::ActivateGreatPerson { unit: gp });
        let report = sim.execute(A, cmd.clone()).unwrap();
        assert_eq!(report, resumed.execute(A, cmd).unwrap());
        assert!(sim.state() == resumed.state());
        let s = sim.state();
        assert!(s.is_at_war(A, B));
        assert_eq!(s.diplomacy().get(A, C).influence_blocked, blocked);
        assert_eq!(s.diplomacy().get(A, C).peace_until, 0);
        let transitions: Vec<_> = report
            .events
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    GameEvent::WarDeclared { .. } | GameEvent::PeaceMade { .. }
                )
            })
            .collect();
        if blocked {
            assert!(transitions.is_empty());
            assert_eq!(s.suzerain(C), Some(B));
            assert_eq!(s.diplomacy().war_cause(C, A), Some(Suzerain(B)));
        } else {
            assert_eq!(
                transitions,
                [
                    GameEvent::PeaceMade { a: C, b: A },
                    GameEvent::WarDeclared {
                        aggressor: C,
                        target: B
                    }
                ]
            );
            assert_eq!(s.suzerain(C), Some(A));
            assert!(!s.is_at_war(A, C));
            assert_eq!(s.diplomacy().war_cause(C, B), Some(Suzerain(A)));
            assert_eq!(s.effective_envoys(A, C), 5);
            assert_eq!(s.effective_envoys(B, C), 0);
        }
    }
}

#[test]
fn tupac_checks_live_defenses_and_based_aircraft() {
    use c6_state::air::Base;
    let (r, ids) = stock_rules();
    let (sim, gp) = visit("tupac_amaru", true);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = w.state().players().get(B).unwrap().capital;
    let aerodrome = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    for (kind, x) in [(ids.encampment, 13), (aerodrome, 16)] {
        w.claim_plot_for_city(city, plot(x));
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District {
                kind,
                plot: plot(x),
            },
        );
    }
    let base = w.state().board().district(plot(16)).unwrap();
    let plane = spawn(&mut w, B, ids.fighter, 16);
    w.base_aircraft(plane, Base::Aerodrome(base));
    let camp = w.state().board().district(plot(13)).unwrap();
    for pillaged in [false, true] {
        let mut state = state.clone();
        state
            .world_mut(&mut DeltaLog::new())
            .edit_district(camp, |d| d.pillaged = pillaged);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        activate(&mut sim, gp);
        let sites: Vec<_> = sim
            .state()
            .units()
            .iter()
            .filter(|(_, u)| u.owner == A && u.kind == ids.musketman)
            .map(|(_, u)| u.plot)
            .collect();
        assert_eq!(sites.len(), 1 + usize::from(pillaged));
        assert!(sites.contains(&plot(14)));
        assert_eq!(sites.contains(&plot(13)), pillaged);
    }
}

#[test]
fn tange_grants_end_on_replacement_of_the_city_center_and_districts() {
    use c6_sim::diplomacy::deals::Order::{Accept, Offer};
    use c6_state::diplomacy::{Payment, Terms};
    let (r, ids) = stock_rules();
    let (sim, _, gp) = setup("kenzo_tange", None, |w, _| {
        w.set_met(A, B);
        let gift = found(w, A, 8);
        economy::complete_item(
            r,
            w,
            &SimRuntime::rebuild(w.state()),
            gift,
            ProductionItem::District {
                kind: ids.campus,
                plot: plot(9),
            },
        );
    });
    let mut state = sim.snapshot();
    let gift = state.board().city_owner(plot(8)).unwrap();
    state.world_mut(&mut DeltaLog::new()).move_unit(gp, plot(8));
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    activate(&mut sim, gp);
    assert_eq!(sim.state().great_people().adjacency_tourism.len(), 2);
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                give: Payment {
                    cities: vec![gift],
                    ..Default::default()
                },
                ..Default::default()
            },
        }),
    )
    .unwrap();
    let mut sim = restore(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    assert_eq!(sim.state().cities().get(gift).unwrap().owner, B);
    assert!(sim.state().great_people().adjacency_tourism.is_empty());
}

#[test]
fn tange_reads_mali_center_faith_and_ignores_food() {
    let (r, i) = stock_rules();
    let (mut sim, city, gp) = setup("kenzo_tange", Some(DistrictRole::Center), |w, _| {
        w.player_mut(A).unwrap().set_leader(Some(Leader::MansaMusa));
        // GOTM 226, second city at 2888. Its six neighbors are three
        // flat deserts, two desert hills and a desert mountain.
        for (n, p) in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(2))
            .into_iter()
            .enumerate()
        {
            if n == 0 {
                w.set_terrain(p, Terrain::Mountain, false);
            } else {
                w.set_terrain(p, Terrain::Desert, n <= 2);
            }
        }
    });
    let y = economy::district_adjacency_yields(r, sim.state(), i.city_center, plot(2));
    assert_eq!((y.food, y.faith), (500, 500));
    assert_eq!(economy::city_yields(r, sim.state(), city).faith, 500);
    // Controlled activation. The save only gives aggregate Engineer counts.
    let tourism = |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
    let before = tourism(sim.state());
    activate(&mut sim, gp);
    assert_eq!(tourism(sim.state()), before + 2);
}
