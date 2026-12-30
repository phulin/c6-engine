use super::*;
use c6_core::{BuildingKind, DistrictKind, TechKind};

fn dam_mission(established: bool) -> (Simulator, CityId) {
    use c6_core::Direction;
    use c6_rules::{DistrictRole, Feature, GovernorPromotion};
    let rules = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let home = sim.state().players().get(A).unwrap().capital;
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (x, river, owner) in [(3, 2, home), (1, 3, home), (15, 1, city), (17, 1, city)] {
        w.claim_plot_for_city(owner, plot(x));
        w.set_feature(plot(x), Feature::Floodplains);
        w.set_river(plot(x), Direction::East);
        w.set_river(plot(x), Direction::NorthEast);
        w.set_floodplain(plot(x), river, 0x3f);
        if owner == home {
            w.set_improvement(plot(x), c6_core::ImprovementKind::Farm);
        }
    }
    w.set_river(plot(17), Direction::West);
    w.add_floodplain_edge(plot(17), 2, Direction::West.bit());
    let kind = rules
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Dam)
        .unwrap()
        .kind;
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(17),
        },
    );
    {
        let promo = GovernorPromotion::ReinforcedMaterials;
        let g = promo.governor();
        w.edit_governors(B, |gov, assignments| {
            gov.earned[g as usize] = 1 | promo.bit();
            assignments[g as usize] = city;

            gov.sites
                .push((g, city, g.turns_to_establish() - u8::from(!established)));
        });
    }
    *w.gameplay_rng() = roll_seed(196..216);
    let (mut sim, _) = advance(state, 8);
    sim.execute(A, operate(Mission::BreachDam)).unwrap();
    (sim, city)
}

#[test]
fn dam_breach_hits_both_rivers_and_protects_established_liang_only_from_flood() {
    for established in [false, true] {
        let (sim, city) = dam_mission(established);
        assert_eq!(completion(&sim), 16);
        let (sim, events) = advance(sim.snapshot(), 16);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Success,
                ..
            }]
        ));
        let state = sim.state();
        let board = state.board();
        let damaged = |x| {
            state
                .districts()
                .get(board.district(plot(x)).unwrap())
                .unwrap()
                .pillaged
        };
        assert!(damaged(17));
        assert_eq!(damaged(15), !established);
        for kind in [BuildingKind::Factory, BuildingKind::Workshop] {
            assert_eq!(
                state
                    .cities()
                    .get(city)
                    .unwrap()
                    .has_operating_building(kind),
                established
            );
        }
        assert!(board.is_improvement_pillaged(plot(3)));
        assert!(!board.is_improvement_pillaged(plot(1)));
        assert_eq!(board.floodplain(plot(17)).unwrap().edges.count_ones(), 2);
    }
}

#[test]
fn contaminated_or_pillaged_dam_aborts_before_the_roll() {
    let (sim, _) = dam_mission(false);
    for fallout in [false, true] {
        let mut state = sim.snapshot();
        let id = state.board().district(plot(17)).unwrap();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if fallout {
            w.set_fallout(plot(17), 5);
        } else {
            w.edit_district(id, |d| d.pillaged = true);
        }
        let (mut after, events) = advance(state, 9);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Aborted,
                ..
            }]
        ));
        assert_eq!(after.state().rng(), sim.state().rng());
        assert!(after.execute(A, operate(Mission::BreachDam)).is_err());
    }
}

#[test]
fn fallout_on_a_second_dam_invalidates_the_first_target() {
    let (sim, city) = dam_mission(false);
    let mut state = sim.snapshot();
    let kind = state
        .districts()
        .get(state.board().district(plot(17)).unwrap())
        .unwrap()
        .kind;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.claim_plot_for_city(city, plot(18));
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(18),
        },
    );
    w.set_fallout(plot(18), 5);
    let (_, events) = advance(state, 9);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
}

#[test]
fn tech_theft_prefers_critical_then_last_in_definition_order_even_without_completed_research() {
    let rules = stock_rules();
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot: plot(17),
        },
    );
    let tech = |key: &str| rules.techs.iter().find(|t| t.key == key).unwrap().kind;
    w.player_mut(B)
        .unwrap()
        .techs
        .insert(tech("future_tech").index());
    let mut empty = Simulator::from_snapshot(state.clone());
    assert!(empty.execute(A, operate(Mission::StealTechBoost)).is_err());
    let normal = tech("robotics");
    for (available, expected) in [
        ([TechKind::Writing, TechKind::Archery], TechKind::Writing),
        ([TechKind::Rocketry, normal], TechKind::Rocketry),
        (
            [TechKind::Rocketry, tech("advanced_ai")],
            tech("advanced_ai"),
        ),
    ] {
        let mut prepared = state.clone();
        let mut w = prepared.world_mut(&mut context);
        w.player_mut(B)
            .unwrap()
            .tech_boosts
            .insert(expected.index());
        for k in available {
            if k != expected {
                w.player_mut(B).unwrap().techs.insert(k.index());
            }
        }
        *w.gameplay_rng() = roll_seed(196..216);
        let mut sim = Simulator::from_snapshot(prepared);
        sim.execute(A, operate(Mission::StealTechBoost)).unwrap();
        let mut lost = sim.snapshot();
        for t in available {
            lost.world_mut(&mut context)
                .player_mut(A)
                .unwrap()
                .techs
                .insert(t.index());
        }
        let (after, events) = advance(lost, 9);
        assert!(matches!(
            events.as_slice(),
            [GameEvent::SpyMissionResolved {
                outcome: Outcome::Aborted,
                ..
            }]
        ));
        assert_eq!(after.state().rng(), sim.state().rng());
        let (after, _) = advance(sim.snapshot(), 16);
        let boosts = &after.state().players().get(A).unwrap().tech_boosts;
        for t in available {
            assert_eq!(boosts.contains(t.index()), t == expected);
        }
    }
}

fn siphon_mission() -> (Simulator, CityId) {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 8);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::CommercialHub,
            plot: plot(17),
        },
    );
    w.player_mut(B).unwrap().set_gold(0);
    *w.gameplay_rng() = roll_seed(196..216);
    let (mut sim, _) = advance(state, 8);
    sim.execute(A, operate(Mission::SiphonFunds)).unwrap();
    (sim, city)
}

#[test]
fn siphon_records_peak_before_completion_then_charges_future_city_income() {
    let rules = stock_rules();
    let (sim, city) = siphon_mission();
    let start = sim.state().players().get(A).unwrap().gold;
    let (sim, _) = advance(sim.snapshot(), 9);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .add_city_building(city, BuildingKind::Market);
    let payout = (economy::city_yields(rules, &state, city).gold / 100 + 1) * 8;
    let (sim, _) = advance(state, 10);
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    state
        .world_mut(&mut context)
        .pillage_building(city, BuildingKind::Market);
    assert!((economy::city_yields(rules, &state, city).gold / 100 + 1) * 8 < payout);
    let (sim, _) = advance(state, 15);
    let (sim, events) = advance(sim.snapshot(), 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    assert_eq!(
        sim.state().players().get(A).unwrap().gold,
        start + i64::from(payout) * 100
    );
    assert_eq!(sim.state().players().get(B).unwrap().gold, 0);
    assert_eq!(
        sim.state().cities().get(city).unwrap().siphoned_gold,
        payout
    );
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.player_mut(B).unwrap().set_gold(10000);
    let home = w.state().players().get(A).unwrap().capital;
    w.edit_city(home, |c| {
        c.queue.push(c6_sim::state::ProductionOrder {
            item: ProductionItem::Unit(c6_core::UnitKind::Warrior),
            cost: 100000,
            progress: 0,
            fraction: 0,
        })
    });
    {
        let p = w.player_mut(A).unwrap();
        p.set_current_tech(Some(TechKind::Rocketry));
        p.set_current_civic(Some(rules.civics.last().unwrap().kind));
    }
    let income = economy::city_yields(rules, &state, city).gold / 100;
    assert!(income > 1);
    let activation = |mut state: GameState, owed: i32| {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_city(city, |c| c.siphoned_gold = owed);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        sim.execute(A, Command::EndTurn).unwrap();
        (
            sim.state().players().get(B).unwrap().gold,
            sim.state().cities().get(city).unwrap().siphoned_gold,
        )
    };
    let (untouched, _) = activation(state.clone(), 0);
    assert_eq!(
        activation(state.clone(), payout),
        (untouched - i64::from(income) * 100, payout - income)
    );
    assert_eq!(activation(state, 1), (untouched - 100, 0));
}

#[test]
fn siphon_does_not_sample_the_completion_turn() {
    let (sim, city) = siphon_mission();
    let (sim, _) = advance(sim.snapshot(), 15);
    let mut state = sim.snapshot();
    let rules = stock_rules();
    let payout = (economy::city_yields(rules, &state, city).gold / 100 + 1) * 8;
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .add_city_building(city, BuildingKind::Market);
    let (sim, _) = advance(state, 16);
    assert_eq!(
        sim.state().cities().get(city).unwrap().siphoned_gold,
        payout
    );
}

// A lone City Center is a weight-one police choice. XP2 consumes
// that choice before the second roll determines escape.
fn escape_seed(range: std::ops::Range<u32>) -> c6_core::StockRng {
    (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&state| {
            let mut rng = state;
            rng.below(1);
            range.contains(&rng.below(216))
        })
        .unwrap()
}

fn escape(route: c6_core::DistrictKind) -> Command {
    Command::Espionage(Order::Escape { spy: 0, route })
}

#[test]
fn escape_routes_use_weighted_police_and_hold_gold_until_the_agent_escapes() {
    let (sim, city) = siphon_mission();
    let (sim, _) = advance(sim.snapshot(), 15);
    let mut s = sim.snapshot();
    // Mission roll 11 against 13. Police cover the Hub and the escape roll is 12.
    *s.world_mut(&mut c6_sim::SimRuntime::setup()).gameplay_rng() = (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|rng| {
            let mut r = rng.clone();
            (108..135).contains(&r.below(216))
                && r.below(3) > 0
                && (135..160).contains(&r.below(216))
        })
        .unwrap();
    let (mut sim, events) = advance(s, 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyEscapeRequired { success: true, .. }]
    ));
    let before = sim.snapshot();
    let gold = before.players().get(A).unwrap().gold;
    assert_eq!(before.cities().get(city).unwrap().siphoned_gold, 0);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spy_escape_routes(0)
            .collect::<Vec<_>>(),
        vec![DistrictKind::CityCenter, DistrictKind::CommercialHub]
    );
    assert!(matches!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::EscapeSpy(0)))
    ));
    for cmd in [
        escape(DistrictKind::Harbor),
        Command::Espionage(Order::Recall { spy: 0 }),
        operate(Mission::GainSources),
    ] {
        assert!(sim.execute(A, cmd).is_err());
    }
    assert_eq!(sim.state(), &before);
    let mut caught = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&before).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let report = caught
        .execute(A, escape(DistrictKind::CommercialHub))
        .unwrap();
    assert_eq!(
        caught
            .state()
            .diplomacy()
            .promise(B, A, c6_sim::state::diplomacy::PromiseKind::Espionage)
            .incursion,
        Some(16)
    );
    assert!(report.events.iter().any(|e| matches!(
        e,
        GameEvent::SpyMissionResolved {
            outcome: Outcome::SuccessCaptured,
            ..
        }
    )));
    assert_eq!(caught.state().players().get(A).unwrap().gold, gold);
    assert_eq!(caught.state().cities().get(city).unwrap().siphoned_gold, 0);
    assert_eq!(
        caught.state().players().get(A).unwrap().espionage.spies[0]
            .unwrap()
            .captured_by,
        Some(B)
    );

    let report = sim.execute(A, escape(DistrictKind::CityCenter)).unwrap();
    assert!(report.events.iter().any(|e| matches!(
        e,
        GameEvent::SpyMissionResolved {
            outcome: Outcome::SuccessEscaped,
            ..
        }
    )));
    let debt = sim.state().cities().get(city).unwrap().siphoned_gold;
    assert!(
        sim.state()
            .diplomacy()
            .promise(B, A, c6_sim::state::diplomacy::PromiseKind::Espionage)
            .incursion
            .is_none()
    );
    assert!(debt > 0);
    assert_eq!(
        sim.state().players().get(A).unwrap().gold,
        gold + i64::from(debt) * 100
    );
    assert_eq!(completion(&sim), 20);
    assert!(sim.execute(A, escape(DistrictKind::CityCenter)).is_err());
    assert!(
        sim.execute(A, Command::Espionage(Order::Recall { spy: 0 }))
            .is_err()
    );
    let (mut returned, _) = advance(sim.snapshot(), 20);
    returned.execute(A, operate(Mission::Counterspy)).unwrap();
}

#[test]
fn exposed_heist_keeps_the_original_work_in_place_until_escape() {
    let (mut sim, home, city) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(160..181);
    let (sim, events) = advance(state, 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyEscapeRequired { success: true, .. }]
    ));
    assert_eq!(sim.state().cities().get(city).unwrap().works.len(), 3);
    assert!(sim.state().cities().get(home).unwrap().works.is_empty());
    for (range, escaped) in [(181..196, true), (108..135, false)] {
        let mut restored: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        *restored
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .gameplay_rng() = escape_seed(range);
        let mut after = Simulator::from_snapshot(restored).with_runtime_verification(true);
        after.execute(A, escape(DistrictKind::CityCenter)).unwrap();
        assert_eq!(
            after.state().cities().get(city).unwrap().works.len(),
            3 - usize::from(escaped)
        );
        let works = &after.state().cities().get(home).unwrap().works;
        if escaped {
            assert_eq!(works[0].creator, UnitId::new(92));
        } else {
            assert!(works.is_empty());
            assert!(after.state().players().get(A).unwrap().espionage.spies[0].is_none());
        }
    }
}

#[test]
fn failed_heist_can_require_escape_without_loot_or_promotion() {
    let (mut sim, home, _) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(81..108);
    let (sim, events) = advance(state, 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyEscapeRequired { success: false, .. }]
    ));
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = escape_seed(181..196);
    let mut after = Simulator::from_snapshot(state);
    let report = after.execute(A, escape(DistrictKind::CityCenter)).unwrap();
    assert!(report.events.iter().any(|e| matches!(
        e,
        GameEvent::SpyMissionResolved {
            outcome: Outcome::Escaped,
            ..
        }
    )));
    assert_eq!(
        after.state().players().get(A).unwrap().espionage.spies[0]
            .unwrap()
            .choices
            .count(),
        0
    );
    assert!(after.state().cities().get(home).unwrap().works.is_empty());
}

#[test]
fn exposed_sabotage_is_immediate_and_survives_the_agents_capture() {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(135..160);
    let (sim, events) = advance(state, 16);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyEscapeRequired { success: true, .. }]
    ));
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::Factory)
    );
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = escape_seed(135..160);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(A, escape(DistrictKind::CityCenter)).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().espionage.spies[0]
            .unwrap()
            .captured_by,
        Some(B)
    );
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::Factory)
    );
}

#[test]
fn only_a_direct_interception_ends_counterspy_duty_and_offers_a_promotion() {
    use c6_sim::state::espionage::{Spy, Station};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 8);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_spies(B, |agents| {
        agents.push(Some(Spy {
            station: Some(Station {
                city,
                owner: B,
                assignment: None,
            }),
            ..Default::default()
        }))
    });
    w.set_active_player(B);
    let mut sim = Simulator::from_snapshot(state);
    let district = sim.state().board().district(plot(15)).unwrap();
    sim.execute(B, operate(Mission::GuardDistrict(district)))
        .unwrap();
    // A level-one guard raises the threshold to 17. Rolls 9 and 10 kill
    // and capture directly. Roll 12 requires a separate escape.
    for (range, direct) in [(56..81, true), (81..108, true), (135..160, false)] {
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(A);
        *w.gameplay_rng() = roll_seed(range);
        let (after, _) = advance(state, 16);
        let after = if direct {
            after
        } else {
            let mut state = after.snapshot();
            *state.world_mut(&mut context).gameplay_rng() = escape_seed(81..108);
            let mut host = Simulator::from_snapshot(state);
            host.execute(A, escape(DistrictKind::CityCenter)).unwrap();
            host
        };
        let guard = after.state().players().get(B).unwrap().espionage.spies[0].unwrap();
        assert_eq!(guard.station.unwrap().assignment.is_none(), direct);
        assert_eq!(guard.choices.count(), if direct { 3 } else { 0 });
    }
}

#[test]
fn displacement_cancels_pending_escape_and_restores_the_home_post() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    let (mut sim, home, city) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(160..181);
    let (sim, _) = advance(state, 16);
    for reason in 0..3 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        match reason {
            0 => w.transfer_city(city, A),
            1 => {
                w.remove_city(city);
            }
            _ => {
                let mut deal = Deal {
                    from: A,
                    to: B,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Research),
                        ..Default::default()
                    },
                    expires: 46,
                    active: false,
                };
                w.add_deal(deal.clone());
                assert!(
                    w.state().players().get(A).unwrap().espionage.spies[0]
                        .unwrap()
                        .escape
                        .is_some()
                );
                deal.active = true;
                w.add_deal(deal);
            }
        }
        let spy = w.state().players().get(A).unwrap().espionage.spies[0].unwrap();
        assert!(spy.escape.is_none());
        let station = spy.station.unwrap();
        assert_eq!(station.city, home);
        assert!(station.assignment.is_none());
        assert!(w.state().cities().get(home).unwrap().works.is_empty());
        assert!(
            !c6_sim::engine::iter_obligations(sim.rules(), w.state(), A)
                .any(|ob| matches!(ob, Obligation::EscapeSpy(_)))
        );
    }
}

#[test]
fn alliance_displaces_on_map_agents_at_ratification_and_expiry_but_travel_continues() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .add_deal(Deal {
            from: B,
            to: A,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Cultural),
                ..Default::default()
            },
            expires: 31,
            active: true,
        });
    assert_eq!(
        state.players().get(A).unwrap().espionage.spies[0]
            .unwrap()
            .station
            .unwrap()
            .city,
        city
    );
    let (sim, _) = advance(state, 2);
    let spy = |s: &GameState| s.players().get(A).unwrap().espionage.spies[0].unwrap();
    assert!(!spy(sim.state()).on_map());
    let (sim, _) = advance(sim.snapshot(), 8);
    assert!(spy(sim.state()).on_map());
    assert_eq!(spy(sim.state()).station.unwrap().city, city);
    assert!(sim.validate(A, &operate(Mission::ListeningPost)).is_err());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(31);
    w.remove_deal(0);
    let (mut sim, _) = advance(state, 31);
    sim.execute(A, operate(Mission::Counterspy)).unwrap();
}

#[test]
fn exposed_heist_rechecks_city_slots_and_awards_escape_after_storage_fills() {
    let (mut sim, home, target) = heist();
    sim.execute(A, operate(Mission::GreatWorkHeist)).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    *s.world_mut(&mut context).gameplay_rng() = roll_seed(160..181);
    let (sim, _) = advance(s, 16);
    for storage in [false, true] {
        let mut s: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut w = s.world_mut(&mut context);
        let mut filled = w.state().cities().get(target).unwrap().works[0];
        filled.slot.city = home;
        filled.creator = UnitId::new(99);
        w.edit_works(home, |works| works.push(filled));
        let first = found(&mut w, A, 6);
        let last = found(&mut w, A, 10);
        w.transfer_city(first, B);
        w.transfer_city(first, A);
        if storage {
            for city in [first, last] {
                w.add_city_building(city, BuildingKind::Amphitheater);
            }
        }
        *w.gameplay_rng() = escape_seed(181..196);
        let mut after = Simulator::from_snapshot(s).with_runtime_verification(true);
        after.execute(A, escape(DistrictKind::CityCenter)).unwrap();
        let state = after.state();
        assert_eq!(state.cities().get(target).unwrap().works.len(), 2);
        assert!(state.cities().get(last).unwrap().works.is_empty());
        let items = &state.cities().get(first).unwrap().works;
        assert_eq!(items.len(), usize::from(storage));
        if storage {
            assert_eq!(items[0].creator, UnitId::new(92));
        }
        assert!(state.players().get(A).unwrap().espionage.spies[0].is_some());
    }
}
