use super::*;
use c6_core::{CivicKind, UnitKind};
use c6_sim::CityOrder;
use c6_sim::diplomacy::loyalty::{loyalty_per_turn_q8, settle_city_loyalty};

fn delta(sim: &Simulator, id: CityId) -> i32 {
    loyalty_per_turn_q8(sim.state(), id)
}

#[test]
fn pressure_requires_contact_and_interpolates_in_fixed_point() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, B, 6);
        w.set_city_population(other, 2);
        city
    });
    assert_eq!(delta(&sim, city), 20 * 256);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(A, B);
    // Four remote citizens at distance four exert 4 * 153 ticks against
    // 512 local ticks. The ratio is 306 and the interpolation factor is 25.
    assert_eq!(loyalty_per_turn_q8(w.state(), city), -500);
    w.set_city_loyalty(city, 2);
    assert!(!settle_city_loyalty(&mut w, city));
    let mut saved: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(saved.cities().get(city).unwrap().loyalty_q8(), 12);
    {
        let mut changed = saved.clone();
        let other = changed.players().get(B).unwrap().capital;
        changed
            .world_mut(&mut context)
            .set_city_population(other, 1);
        let sim = Simulator::from_snapshot(changed);
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .filter(|c| c.owner == A)
                .map(|c| c.identity.trend),
            Some(c6_sim::diplomacy::loyalty::LoyaltyTrend::Losing { turns: 1 })
        );
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .filter(|c| c.owner == B)
                .map(|c| c.identity.trend),
            None
        );
    }
    assert_eq!(
        saved.cities().get(city).unwrap().identity.last_change_q8,
        -500
    );
    assert!(settle_city_loyalty(
        &mut saved.world_mut(&mut context),
        city
    ));
}

#[test]
fn pressure_rounds_each_city_before_combining_an_owners_contributions() {
    use c6_sim::diplomacy::loyalty::identity_pressure_q8;
    use c6_sim::state::{ProductionItem, ProductionOrder};

    let (sim, (target, capital, outpost)) = scenario(&[PlayerKind::Major; 2], |w| {
        let target = found(w, A, 10);
        let capital = found(w, B, 6);
        let outpost = found(w, B, 14);
        w.set_met(A, B);
        (target, capital, outpost)
    });
    let mut state = sim.snapshot();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rate = |s: &GameState| identity_pressure_q8(s, s.cities().get(target).unwrap());
    w.set_age(B, c6_rules::Age::Golden);
    assert_eq!(rate(w.state()), -480);
    // At distance four, dominance gives 478 + 286 = 764. Applying
    // dominance to the rounded total gives 763 and a rate of -1240.
    w.set_tourism_dominance(B, A, true);
    assert_eq!(rate(w.state()), -1260);
    w.set_city_population(outpost, 2);
    assert_eq!(rate(w.state()), -2680);
    w.set_city_population(outpost, 1);
    w.append_city_order(
        outpost,
        ProductionOrder {
            item: ProductionItem::Project(c6_core::ProjectKind::BreadAndCircuses),
            cost: 2500,
            progress: 0,
            fraction: 0,
        },
    );
    assert_eq!(rate(w.state()), -2220);
    w.clear_city_queue(outpost);
    assert_eq!(rate(w.state()), -1260);
    w.set_capital(B, CityId::NONE);
    assert_eq!(rate(w.state()), 860);
    w.set_capital(B, capital);
    w.transfer_city(outpost, A);
    assert_eq!(rate(w.state()), 1000);
    w.remove_city(outpost).unwrap();
    assert_eq!(rate(w.state()), 180);
}

#[test]
fn court_of_love_reaches_the_zero_population_ring() {
    use c6_sim::diplomacy::loyalty::identity_pressure_q8;
    use c6_sim::state::works::{Slot, Venue, Work};
    let (sim, (target, palace)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(B, Some(c6_rules::Leader::EleanorFrance));
        w.set_met(A, B);
        (found(w, A, 2), found(w, B, 12))
    });
    let mut state = sim.snapshot();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rate = |s: &GameState| identity_pressure_q8(s, s.cities().get(target).unwrap());
    let slot = Slot {
        city: palace,
        venue: Venue::Building(BuildingKind::Palace),
        index: 0,
    };
    w.add_city_work(
        palace,
        Work {
            slot,
            kind: c6_rules::WorkKind::Relic,
            relic: Some(0),
            creator: UnitId::NONE,
            authorship: None,
            artifact: None,
            movable_on: 0,
        },
    );
    assert_eq!(rate(w.state()), 19 * 256);
    w.set_city_rejected_independence(palace, B, true);
    assert_eq!(rate(w.state()), 20 * 256);
    w.set_city_rejected_independence(palace, B, false);
    assert_eq!(rate(w.state()), 19 * 256);
    w.remove_work(slot).unwrap();
    assert_eq!(rate(w.state()), 20 * 256);
}

#[test]
fn garrisons_only_add_granted_bonuses_and_the_cap_is_on_population() {
    for (policy, occupation, bonus) in [
        (None, false, 0),
        (Some("limitanei"), false, 2),
        (Some("martial_law"), true, 12),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            spawn(w, A, UnitKind::Warrior, 2);
            w.set_city_occupied(city, occupation);
            if let Some(key) = policy {
                let kind = stock_rules()
                    .policies
                    .iter()
                    .find(|p| p.key == key)
                    .unwrap()
                    .kind;
                w.add_active_policy(A, kind);
            }
            city
        });
        assert_eq!(delta(&sim, city), (20 + bonus) * 256, "{policy:?}");
    }
}

#[test]
fn city_state_uses_the_highest_envoy_count() {
    let (sim, city) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 13);
            found(w, C, 19);
            w.add_envoys(B, A, 3);
            w.add_envoys(C, A, 5);
            city
        },
    );
    assert_eq!(delta(&sim, city), 50 * 256);
}

const D: PlayerId = PlayerId::new(3);
fn accession(previous: i64) -> (Simulator, CityId) {
    let (mut sim, city) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::FreeCities,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let city = found(w, B, 10);
            // Neither tree needs a decision after the last city leaves.
            w.set_current_tech(B, Some(c6_core::TechKind::Mining));
            w.set_current_civic(B, Some(CivicKind::CodeOfLaws));

            for (owner, x) in [(C, 6), (D, 14)] {
                let other = found(w, owner, x);
                w.set_city_population(other, 10);
                w.set_met(B, owner);
            }
            w.set_city_loyalty(city, 1);
            w.set_human_difficulty(C, Some(c6_rules::Difficulty::Prince));
            if previous > 0 {
                w.add_city_identity_accumulated(city, C, previous);
            }
            city
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    (sim, city)
}

#[test]
fn tied_free_city_stays_independent_and_accumulates_both_identities() {
    let (sim, city) = accession(0);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, B);
    assert_eq!(c.loyalty_q8(), 0);
    assert_eq!(c.identity.accumulated, [(C, 3060), (D, 3060)]);
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn one_tick_breaks_a_tie_and_rejecting_preserves_other_influence() {
    let (sim, city) = accession(1);
    assert_eq!(sim.state().active_player(), C);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, C);
    let mut branch = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
    );
    branch
        .execute(
            C,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Reject,
            }),
        )
        .unwrap();
    let c = branch.state().cities().get(city).unwrap();
    assert_eq!(c.owner, B);
    assert_eq!(c.loyalty_q8(), 100 * 256);
    assert!(c.identity.rejected.contains(C.index()));
    assert_eq!(c.identity.accumulated, [(D, 3060)]);
    assert!(branch.state().pending_capture().is_none());
    let score = |sim: &Simulator| sim.state().players().get(C).unwrap().ages.era_score;
    assert_eq!(score(&branch), score(&sim));
    let baseline = score(&sim);
    let mut keep = sim;
    keep.execute(
        C,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert_eq!(score(&keep), baseline + 2);
}

#[test]
fn eleanor_can_receive_two_rebellions_directly_in_city_order() {
    let (mut sim, cities) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let cities = [found(w, B, 6), found(w, B, 14)];
            w.set_leader(C, Some(c6_rules::Leader::EleanorFrance));
            let rival = found(w, C, 10);
            w.set_city_population(rival, 30);
            w.set_met(B, C);
            found(w, D, 2);
            for id in cities {
                w.set_city_loyalty(id, 1);
            }
            cities
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.state().players().slot_count(), 4);
    assert_eq!(sim.state().active_player(), C);
    for city in cities {
        assert!(sim.state().pending_capture().is_none());
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.owner, C);
        assert!(!c.occupied);
        assert_eq!(c.identity.rebelled_from, Some(B));
    }
    sim.execute(C, Command::ForceEndTurn).unwrap();
    for city in cities {
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.identity.rebelled_from.is_none());
    }
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn grievances_are_net_and_capped_in_q8_even_after_occupation() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.set_city_original_owner(city, B);
        city
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let raw = |s: &GameState| loyalty_per_turn_q8(s, city);
    let baseline = raw(w.state());
    w.add_grievances(A, B, 123);
    w.add_grievances(B, A, 100);
    assert_eq!(raw(w.state()), baseline - 23 * 6);
    w.add_grievances(A, B, 600);
    assert_eq!(raw(w.state()), baseline - 10 * 256);
    w.add_grievances(B, A, 800);
    assert_eq!(raw(w.state()), baseline);
}

#[test]
fn dido_only_protects_founded_coastal_cities_on_the_home_continent() {
    for (continent, coastal, founder, protected) in [
        (1, true, A, true),
        (2, true, A, false),
        (1, false, A, false),
        (1, true, B, false),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_leader(A, Some(c6_rules::Leader::Dido));
            w.set_continent(plot(2), 1);
            w.set_continent(plot(10), continent);
            if coastal {
                w.set_terrain(plot(11), Terrain::Coast, false);
            }
            found(w, A, 2);
            let city = found(w, A, 10);
            let other = found(w, B, 14);
            w.set_city_population(other, 30);
            w.set_met(A, B);
            w.set_city_original_owner(city, founder);
            w.set_city_loyalty(city, 1);
            city
        });
        let mut state = sim.snapshot();
        let rebel =
            settle_city_loyalty(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()), city);
        assert_eq!(rebel, !protected);
        if protected {
            let owner = PlayerView::from_simulator(&sim, A).unwrap();
            assert_eq!(owner.current_loyalty_rate_q8(city), Some(0));
            // Restore 99, then retain that change on a zero-delta turn.
            settle_city_loyalty(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()), city);
            assert_eq!(
                state.cities().get(city).unwrap().identity.last_change_q8,
                99 * 256
            );
        }
        assert_eq!(
            state.cities().get(city).unwrap().loyalty_q8(),
            if protected { 100 * 256 } else { 0 }
        );
    }
}

#[test]
fn majority_religion_tracks_the_founder_and_starvation_adds_a_separate_penalty() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.set_religion(A, Some(c6_core::ReligionId::new(0)));
        city
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let raw = |s: &GameState| loyalty_per_turn_q8(s, city);
    let baseline = raw(w.state());
    for (id, change) in [(0, 3), (1, -3)] {
        w.clear_city_faiths(city);
        w.add_city_religion_pressure(city, c6_core::ReligionId::new(id), 100);
        assert_eq!(raw(w.state()), baseline + change * 256);
    }
    w.clear_city_faiths(city);
    w.set_city_population(city, 2);
    w.set_city_worked_plots(city, Vec::new());
    assert!(economy::city_yields(w.state(), city).food < 400);
    assert_eq!(raw(w.state()), baseline - 4 * 256);
}

#[test]
fn bread_and_circuses_uses_only_the_active_order_and_refreshes_cost_at_completion() {
    use c6_sim::state::{ProductionItem, ProductionOrder};
    let rules = stock_rules();
    for (key, water) in [
        ("bread_and_circuses", false),
        ("water_bread_and_circuses", true),
    ] {
        let project = rules.projects.iter().find(|p| p.key == key).unwrap();
        let item = ProductionItem::Project(project.kind);
        let (sim, (local, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
            let local = found(w, A, 2);
            let rival = found(w, B, 7);
            w.set_city_population(local, 2);
            w.set_city_loyalty_q8(local, 51 * 256 + 123);
            w.set_met(A, B);
            assert!(economy::can_produce(w.state(), local, item).is_err());
            if water {
                w.set_terrain(plot(3), Terrain::Coast, false);
            }
            w.insert_district(c6_sim::state::District {
                id: c6_core::DistrictId::NONE,
                city: local,
                kind: project.district,
                plot: plot(3),
                completed: true,
                pillaged: false,
                hp: 0,
                max_hp: 0,
                outer_hp: 0,
                outer_max_hp: 0,
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
            });
            (local, rival)
        });
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        economy::can_produce(w.state(), local, item).unwrap();
        let cost = economy::production_cost_hundredths(w.state(), A, item);
        assert_eq!(cost, 2500);
        w.append_city_order(
            local,
            ProductionOrder {
                item: ProductionItem::Unit(UnitKind::Warrior),
                progress: 0,
                fraction: 0,
                cost: 4000,
            },
        );
        w.append_city_order(
            local,
            ProductionOrder {
                item,
                progress: 0,
                fraction: 0,
                cost,
            },
        );
        let raw = |s: &GameState| loyalty_per_turn_q8(s, rival);
        assert_eq!(raw(w.state()), 0);
        w.remove_city_order(local, 0);
        // Two capital citizens plus the active project's extra point per citizen.
        assert_eq!(raw(w.state()), -5 * 256);
        w.grant_civic(A, CivicKind::new(0));
        assert_eq!(
            economy::production_cost_hundredths(w.state(), A, item),
            2800
        );
        assert_eq!(economy::credit_production(&mut w, local, 2500), None);
        assert_eq!(economy::credit_production(&mut w, local, 300), Some(item));
        assert_eq!(
            w.state().cities().get(local).unwrap().loyalty_q8(),
            71 * 256 + 123
        );
        assert_eq!(raw(w.state()), 0);
        economy::can_produce(w.state(), local, item).unwrap();
        economy::complete_item(&mut w, local, item);
        economy::complete_item(&mut w, local, item);
        assert_eq!(
            w.state().cities().get(local).unwrap().loyalty_q8(),
            100 * 256
        );
    }
}

#[test]
fn garrison_commander_includes_own_city_and_the_tenth_ring_only_when_established() {
    use c6_rules::{GovernorKind::Victor, GovernorPromotion::GarrisonCommander};
    for (distance, bonus) in [(10, 4), (11, 0)] {
        let (sim, (post, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            let post = found(w, A, 1);
            let other = found(w, A, 1 + distance);
            found(w, B, 21);
            w.set_governor_assignment(A, Victor, post);
            w.set_governor_earned(A, Victor, 1 | GarrisonCommander.bit());
            w.add_governor_site(A, Victor, post, 2);
            (post, other)
        });
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .advance_governors(A);
        for (city, points) in [(post, 4), (other, bonus)] {
            let after = loyalty_per_turn_q8(&state, city);
            assert_eq!(after - delta(&sim, city), points * 256);
        }
    }
}

#[test]
fn visiting_emissary_credits_governor_owner_and_respects_rejection_and_liberation() {
    use c6_rules::{GovernorKind::Amani, GovernorPromotion::Emissary};
    let free = PlayerId::new(3);
    let (sim, (post, city)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::FreeCities,
        ],
        |w| {
            found(w, A, 1);
            found(w, B, 16);
            let post = found(w, C, 11);
            let city = found(w, free, 21);
            w.set_city_loyalty(city, 50);
            w.set_governor_assignment(A, Amani, post);
            w.set_governor_earned(A, Amani, 1 | Emissary.bit());
            w.add_governor_site(A, Amani, post, 4);
            (post, city)
        },
    );
    for mode in 0..3 {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.advance_governors(A);
        if mode == 1 {
            w.set_city_rejected_independence(city, A, true);
        }
        if mode == 2 {
            w.set_city_identity_liberator(city, Some(A));
        }
        let after = loyalty_per_turn_q8(w.state(), city);
        let expected = if mode == 0 { 2 * 256 } else { 0 };
        assert_eq!(delta(&sim, city) - after, expected);
        // In the host city two virtual envoys give +4, Emissary gives -2.
        assert_eq!(
            loyalty_per_turn_q8(w.state(), post) - delta(&sim, post),
            2 * 256
        );
        settle_city_loyalty(&mut w, city);
        let accumulated = &w.state().cities().get(city).unwrap().identity.accumulated;
        assert_eq!(
            accumulated
                .iter()
                .find(|(id, _)| *id == A)
                .map_or(0, |x| x.1),
            i64::from(expected)
        );
    }
}

#[test]
fn a_loyalty_transfer_only_ejects_the_visitors_the_new_owner_would_block() {
    for enforce in [false, true] {
        let (mut sim, (city, guard)) = scenario(
            &[
                PlayerKind::CityState,
                PlayerKind::FreeCities,
                PlayerKind::Major,
                PlayerKind::Major,
            ],
            |w| {
                found(w, A, 21);
                let city = found(w, B, 10);
                w.set_city_loyalty(city, 1);
                let rival = found(w, C, 6);
                w.set_city_population(rival, 25);
                found(w, D, 18);
                w.set_met(B, C);
                w.set_met(C, D);
                if enforce {
                    w.grant_civic(C, CivicKind::EarlyEmpire);
                }
                let guard = spawn(w, D, UnitKind::Warrior, 11);
                w.set_unit_orders(guard, UnitOrders::SLEEP);
                (city, guard)
            },
        );
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        assert_eq!(s.cities().get(city).unwrap().owner, C);
        let u = s.units().get(guard).unwrap();
        assert_eq!(u.plot != plot(11), enforce);
        assert_eq!(
            u.orders,
            if enforce {
                UnitOrders::IDLE
            } else {
                UnitOrders::SLEEP
            }
        );
    }
}

#[test]
fn capital_loss_suspends_age_pressure_and_claimants_follow_source_order() {
    let (sim, (city, capital)) = scenario(
        &[PlayerKind::FreeCities, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 10);
            let capital = found(w, B, 21);
            let source = found(w, B, 5);
            w.set_city_population(source, 4);
            w.set_age(B, c6_rules::Age::Dark);
            found(w, C, 14);
            w.set_met(A, B);
            w.set_met(A, C);
            (city, capital)
        },
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    settle_city_loyalty(&mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().identity.accumulated,
        [(C, 306), (B, 256)]
    );
    w.remove_city(capital).unwrap();
    settle_city_loyalty(&mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().identity.accumulated,
        [(C, 612), (B, 768)]
    );
}
