use super::*;
use c6_core::{BeliefId, BuildingKind};
use c6_sim::progression::{self, culture::*};

fn settle(s: &mut GameState, who: PlayerId) {
    settle_tourism(
        &mut s.world_with_rules(stock_rules(), &mut c6_sim::SimRuntime::setup()),
        who,
    );
}

#[test]
fn visitors_are_limited_by_source_and_prorated_across_met_destinations() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        w.set_met(A, B);
        w.set_met(B, C);
        w.edit_player(B, |player| player.set_lifetime_culture(50_000));
        w.edit_player(C, |player| player.set_lifetime_culture(30_000));
        // At three starting majors, A attracts 4 and C attracts 3 from B.
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 2400);
        w.edit_player(C, |player| player.cumulative_tourism[B.index()] = 1800);
        w.edit_player(C, |player| player.cumulative_tourism[A.index()] = 9000);
        w.edit_player(A, |player| player.set_lifetime_culture(100_000));
    });
    let mut s = sim.snapshot();
    settle(&mut s, A);
    let snapshot = Simulator::from_snapshot(s.clone());
    let ledger =
        c6_sim::progression::culture::international_tourism(snapshot.rules(), snapshot.state(), A);
    // Unmet C stays hidden. Show allocated visitors even when the
    // accumulated balance would otherwise entitle A to four.
    assert_eq!(
        ledger,
        [InternationalTourism {
            source: B,
            visitors: 2,
            cumulative_q8: 2400 * 256,
            rate_q8: 0,
            trading: false,
        }]
    );
    assert_eq!(visiting_tourists(&s, A), 2);
    assert_eq!(domestic_tourists(&s, B), 3);
    assert_eq!(visiting_tourists(&s, C), 0);
    settle(&mut s, C);
    assert_eq!(visiting_tourists(&s, C), 2);
    assert_eq!(domestic_tourists(&s, B), 1);
    assert_eq!(domestic_tourists(&s, A), 10);
    assert!(
        !s.players()
            .get(A)
            .unwrap()
            .tourism
            .dominant_over
            .contains(B.index())
    );
    settle(&mut s, A);
    assert_eq!(domestic_tourists(&s, B), 1);
    assert!(
        s.players()
            .get(A)
            .unwrap()
            .tourism
            .dominant_over
            .contains(B.index())
    );
    assert!(evaluate_culture_victory(&s).is_none());
}

#[test]
fn ties_preserve_dominance_but_do_not_win_and_zero_output_can_lose_it() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_met(A, B);
        w.edit_player(B, |player| player.set_lifetime_culture(20_000));
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 400);
    });
    let mut s = sim.snapshot();
    for (citizens, dominant, victory) in [
        (2, false, false),
        (1, true, true),
        (2, true, false),
        (3, false, false),
    ] {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_player(B, |player| player.set_lifetime_culture(citizens * 10000));
        settle(&mut s, A);
        let restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s, restored);
        let sim = Simulator::from_snapshot(restored);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            c6_sim::progression::culture::visiting_tourists(sim.state(), A),
            1
        );
        assert_eq!(
            view.player().tourism.dominant_over.contains(B.index()),
            dominant
        );
        assert_eq!(domestic_tourists(&s, B), citizens - 1);
        assert_eq!(evaluate_culture_victory(&s).is_some(), victory);
    }
}

#[test]
fn fractional_tourism_survives_reload_and_applies_government_and_border_modifiers() {
    let rules = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        w.set_met(A, B);
        w.set_open_borders(B, A, true);
        w.complete_wonder(rules.wonders[0].kind, city, plot(3));
    });
    let mut s = sim.snapshot();
    assert_eq!(player_tourism_per_turn(rules, &s, A), 2);
    settle(&mut s, A);
    assert_eq!(
        s.players().get(A).unwrap().tourism.from[B.index()].fraction_q8,
        128
    );
    s = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    settle(&mut s, A);
    assert_eq!(s.players().get(A).unwrap().cumulative_tourism[B.index()], 5);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_open_borders(B, A, false);
    w.edit_player(B, |player| {
        player.set_government(
            rules
                .governments
                .iter()
                .find(|g| g.key == "democracy")
                .unwrap()
                .kind,
        )
    });
    settle(&mut s, A);
    let p = s.players().get(A).unwrap();
    assert_eq!(p.cumulative_tourism[B.index()], 6);
    assert_eq!(p.tourism.from[B.index()].fraction_q8, 153);
}

#[test]
fn only_applied_civic_progress_counts_for_domestic_tourists() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |_| {});
    let rules = stock_rules();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    progression::credit_culture(&mut w, A, 100_000);
    assert_eq!(domestic_tourists(w.state(), A), 0);
    let civic = c6_core::CivicKind::MilitaryTradition;
    assert!(progression::boost_civic(&mut w, A, civic));
    let p = w.state().players().get(A).unwrap();
    assert!(p.lifetime_culture > 0);
    assert_eq!(
        p.lifetime_culture,
        i64::from(p.civic_progress[civic.index()])
    );
    w.edit_player(A, |player| player.set_current_civic(Some(civic)));
    assert_eq!(progression::credit_culture(&mut w, A, 0), Some(civic));
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.civic_progress[civic.index()], 0);
    assert_eq!(p.lifetime_culture, i64::from(rules.civic(civic).cost * 100));
    assert!(p.culture_overflow > 0);
}

#[test]
fn conservation_unlocks_each_wall_tier_and_dominance_scales_foreign_pressure() {
    let rules = stock_rules();
    let (sim, b) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 7);
        w.edit_city(a, |c| c.population = 2);
        w.add_city_building(a, BuildingKind::AncientWalls);
        w.add_city_building(a, BuildingKind::MedievalWalls);
        w.set_met(A, B);
        w.edit_player(B, |player| player.set_lifetime_culture(10_000));
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 400);
        b
    });
    let mut state = sim.snapshot();
    let pressure = |s: &GameState| {
        c6_sim::diplomacy::loyalty::loyalty_per_turn(
            c6_sim::World::from_parts(rules, s, sim.runtime()),
            b,
        )
    };
    assert_eq!(player_tourism_per_turn(rules, &state, A), 0);
    let before = pressure(&state);
    settle(&mut state, A);
    assert!(pressure(&state) < before);
    let civic = rules
        .civics
        .iter()
        .find(|c| c.key == "conservation")
        .unwrap()
        .kind;
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(A, |facts| facts.civics.insert(civic.index()));
    assert_eq!(player_tourism_per_turn(rules, &state, A), 3);
}

#[test]
fn religious_tourism_checks_the_destination_majority_and_enlightenment_separately() {
    let rules = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 16);
        w.set_met(A, B);
        for (owner, city, belief) in [(A, a, BeliefId::WorkEthic), (B, b, BeliefId::ChoralMusic)] {
            w.insert_religion(c6_sim::state::Religion {
                id: c6_core::ReligionId::NONE,
                founder: owner,
                holy_city: city,
                founder_belief: BeliefId::Tithe,
                follower_belief: belief,
                worship: None,
                enhancer: None,
            });
        }
        a
    });
    let mut s = sim.snapshot();
    let gained = |s: &mut GameState| {
        let old = s.players().get(A).unwrap().cumulative_tourism[B.index()];
        settle(s, A);
        s.players().get(A).unwrap().cumulative_tourism[B.index()] - old
    };
    assert_eq!(gained(&mut s), 4);
    let civic = rules
        .civics
        .iter()
        .find(|c| c.key == "the_enlightenment")
        .unwrap()
        .kind;
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(B, |facts| facts.civics.insert(civic.index()));
    assert_eq!(gained(&mut s), 2);
    let cristo = rules
        .wonders
        .iter()
        .find(|w| w.key == "cristo_redentor")
        .unwrap()
        .kind;
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .complete_wonder(cristo, city, plot(3));
    assert_eq!(gained(&mut s), 4 + 2);
}

#[test]
fn tourist_and_culture_victory_thresholds_are_constant_across_speeds() {
    for speed in c6_rules::GameSpeed::ALL {
        let (sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            w.set_met(A, B);
            w.edit_player(B, |player| player.set_lifetime_culture(19_999));
            w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 399);
        });
        let mut s = sim.snapshot();
        settle(&mut s, A);
        assert_eq!(visiting_tourists(&s, A), 0);
        assert_eq!(domestic_tourists(&s, B), 1);
        assert!(evaluate_culture_victory(&s).is_none());
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_player(A, |player| player.cumulative_tourism[B.index()] += 1);
        settle(&mut s, A);
        assert_eq!(visiting_tourists(&s, A), 1);
        assert_eq!(domestic_tourists(&s, B), 0);
        assert_eq!(evaluate_culture_victory(&s).unwrap().winner, A);
    }
}

#[test]
fn dominance_estimates_sample_both_rates_and_wait_for_contact() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        w.set_met(A, B);
        w.edit_player(B, |player| player.set_lifetime_culture(120_000));
        w.edit_player(C, |player| player.set_lifetime_culture(90_000));
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 600);
    });
    let mut s = sim.snapshot();
    let check = |s: &GameState, b, c, victory| {
        let from = &s.players().get(A).unwrap().tourism.from;
        for (id, expected) in [(B, b), (C, c)] {
            let known = s.diplomacy().has_met(A, id);
            assert_eq!(
                known
                    .then(|| from[id.index()].turns_until_dominant)
                    .flatten(),
                expected
            );
        }
        let restored = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
        let sim = Simulator::from_snapshot(restored);
        assert_eq!(
            c6_sim::progression::culture::turns_until_culture_victory(sim.state(), A),
            victory
        );
    };
    settle(&mut s, A);
    check(&s, None, None, None);
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.edit_player(B, |player| player.tourism.last_domestic = 11);
        w.edit_player(C, |player| player.tourism.last_domestic = 9);
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] += 600);
    }
    settle(&mut s, A);
    // Two visitors vs ten residents. One new visitor and one new
    // departure close the gap by two. C is still unknown.
    check(&s, Some(5), None, None);
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_met(A, C);
        w.edit_player(B, |player| player.tourism.last_domestic = 10);
        w.edit_player(A, |player| player.cumulative_tourism[B.index()] += 600);
    }
    settle(&mut s, A);
    check(&s, Some(4), Some(8), Some(8));
    // Stationary gap at C removes the joint estimate.
    settle(&mut s, A);
    check(&s, Some(8), None, None);
}
