use super::*;
use c6_core::{BeliefId, DistrictKind, TechKind, UnitKind};
use c6_rules::GreatPersonClass;
use c6_sim::progression::{
    self, ages,
    great_people::{Currency, Order},
    religion,
};
use c6_sim::state::{MomentKey, ProductionItem};

fn settler(s: &GameState, actor: PlayerId) -> UnitId {
    s.units()
        .iter()
        .find_map(|(id, u)| (u.owner == actor && u.kind == UnitKind::Settler).then_some(id))
        .unwrap()
}

fn capital(w: &mut WorldMut<'_>, actor: PlayerId) -> CityId {
    let r = stock_rules();
    let unit = settler(w.state(), actor);
    let site = lifecycle::can_found_city(r, w.state(), actor, unit).unwrap();
    lifecycle::apply_found_city(w, actor, unit, site, String::new())
}

fn last_seat(s: &GameState) -> PlayerId {
    s.players()
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap()
}

fn settle(sim: &mut Simulator, actor: PlayerId) {
    let settler = settler(sim.state(), actor);
    sim.trace_decision(
        actor,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    if actor == C {
        return;
    }
    let city = sim.state().players().get(actor).unwrap().capital;
    sim.trace_decision(
        actor,
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Mining,
        }),
    )
    .unwrap();
    sim.trace_decision(
        actor,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(UnitKind::Warrior),
        }),
    )
    .unwrap();
    assert!(sim.obligations(actor).is_empty());
}

fn patronize(sim: &mut Simulator, actor: PlayerId) {
    let offer = sim
        .state()
        .great_people()
        .offer(GreatPersonClass::Prophet)
        .unwrap();
    sim.trace_decision(
        actor,
        Command::GreatPerson(Order::Patronize(offer.person, Currency::Faith)),
    )
    .unwrap();
}

#[test]
fn turn_500_orders_reverse_the_lead_and_replay_through_score_victory() {
    // Stage only the preceding boundary. Both major activations, city
    // founding, research choices, patronage and all EndTurns run normally.
    let mut s = duel();
    let last = last_seat(&s);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(499);
    ages::record(&mut w, A, ages::Moment::First(MomentKey::FirstShip));
    w.set_active_player(last);
    w.player_mut(B).unwrap().set_faith(100000);
    w.player_mut(C).unwrap().ages.era_score = 1000;
    let mut sim = restore(&s);
    sim.trace_decision(last, Command::EndTurn).unwrap();
    assert_eq!((sim.state().turn(), sim.state().active_player()), (500, A));
    settle(&mut sim, A);
    sim.trace_decision(A, Command::EndTurn).unwrap();
    settle(&mut sim, B);
    let mut replay = restore(sim.state());
    for game in [&mut sim, &mut replay] {
        let view = |actor| PlayerView::from_simulator(game, actor).unwrap();
        let rome = view(A).live_score();
        let china = view(B).live_score();
        assert_eq!((rome.buildings, china.buildings), (2, 1));
        assert!(rome.total() > china.total(), "{rome:?} {china:?}");
        let frozen = view(B).victory_score();
        patronize(game, B);
        let qin = PlayerView::from_simulator(game, B).unwrap();
        assert_eq!(qin.victory_score(), frozen);
        let revised = qin.live_score();
        assert_eq!(revised.great_people, 1);
        assert_eq!(revised.era_score, china.era_score + 3);
        assert_eq!(revised.total(), china.total() + 8);
        assert!(revised.total() > rome.total());
        game.trace_decision(B, Command::EndTurn).unwrap();
        let before = PlayerView::from_simulator(game, C).unwrap().victory_score();
        settle(game, C);
        let minor = PlayerView::from_simulator(game, C).unwrap();
        assert_eq!(minor.live_score().era_score, 0);
        assert_eq!(minor.victory_score(), before);
        assert!(minor.live_score().total() > before);
    }
    replay = restore(replay.state());
    while sim.state().turn() == 500 {
        let actor = sim.state().active_player();
        assert_ne!(
            sim.state().players().get(actor).unwrap().kind,
            PlayerKind::Major
        );
        let result = sim.trace_decision(actor, Command::EndTurn).unwrap();
        assert_eq!(
            result,
            replay.trace_decision(actor, Command::EndTurn).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
        if actor == last {
            assert_eq!(
                result
                    .iter()
                    .filter(|e| matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
                    .count(),
                1
            );
        } else {
            assert!(sim.state().victory().is_none());
        }
    }
    let result = Victory {
        winner: B,
        kind: VictoryKind::Score,
        turn: 501,
    };
    assert_eq!(sim.state().victory(), Some(result));
    assert_eq!(sim.state().phase(), Phase::Finished);
    let mut sim = restore(sim.state());
    assert_eq!(
        sim.trace_decision(A, Command::EndTurn),
        Err(CommandError::GameFinished)
    );
    sim.trace_decision(B, Command::OneMoreTurn).unwrap();
    assert_eq!(sim.state().victory(), Some(result));
}

#[test]
fn a_pillaged_city_and_its_wonder_follow_their_owner_until_destruction() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let r = stock_rules();
    let city = capital(&mut w, A);
    capital(&mut w, B);
    let base = lifecycle::live_score(r, w.state(), A);
    let other = lifecycle::live_score(r, w.state(), B);
    let c = w.state().cities().get(city).unwrap();
    let center = *w.state().districts().get(c.districts[0]).unwrap();
    let plots = w.state().board().geometry().neighbors_raw(c.plot);
    let bath = r
        .leader(w.state().players().get(A).unwrap().leader)
        .unwrap()
        .district(DistrictKind::Aqueduct);
    assert_ne!(bath, DistrictKind::Aqueduct);
    for (plot, kind, completed) in [
        (plots[0], DistrictKind::Campus, true),
        (plots[1], DistrictKind::HolySite, false),
        (plots[2], bath, true),
    ] {
        w.insert_district(c6_sim::state::District {
            plot,
            kind,
            completed,
            pillaged: kind == DistrictKind::Campus,
            ..center
        });
    }
    w.edit_city(city, |c| c.population = 5);
    w.pillage_building(city, c6_core::BuildingKind::Monument);
    w.complete_wonder(c6_core::WonderKind::Stonehenge, city, plots[3]);
    let built = lifecycle::live_score(r, w.state(), A);
    assert_eq!(built.specialty_districts, 1);
    assert_eq!((built.buildings, built.wonders), (3, 1));
    assert_eq!(built.total(), base.total() + 4 + 2 + 16);
    w.transfer_city(city, B);
    let acquired = lifecycle::live_score(r, w.state(), B);
    assert_eq!(acquired.total(), other.total() + 5 + 5 + 2 + 3 + 15);
    assert_eq!(
        lifecycle::live_score(r, w.state(), A).total(),
        base.total() - 8
    );
    w.remove_city(city).unwrap();
    assert_eq!(lifecycle::live_score(r, w.state(), B), other);
}

#[test]
fn a_spent_prophet_and_conversions_outlive_the_founders_last_city() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let r = stock_rules();
    let holy = capital(&mut w, A);
    let foreign = capital(&mut w, B);
    let minor = capital(&mut w, C);
    w.player_mut(A).unwrap().set_faith(100000);
    let mut sim = restore(&s);
    patronize(&mut sim, A);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let prophet = w
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    let faith = religion::apply_found_religion(
        &mut w,
        A,
        prophet,
        holy,
        BeliefId::Tithe,
        BeliefId::WorkEthic,
    );
    assert!(w.state().units().get(prophet).is_none());
    let start = lifecycle::live_score(r, w.state(), A);
    assert_eq!(
        (start.great_people, start.beliefs, start.foreign_conversions),
        (1, 2, 0)
    );
    for city in [foreign, minor] {
        w.edit_city(city, |c| c.found_religion(faith));
    }
    assert_eq!(
        lifecycle::live_score(r, w.state(), A).total(),
        start.total() + 4
    );
    w.transfer_city(minor, A);
    assert_eq!(
        lifecycle::live_score(r, w.state(), A).foreign_conversions,
        1
    );
    w.transfer_city(minor, C);
    w.transfer_city(holy, B);
    w.set_turn(501);
    assert_eq!(lifecycle::reconcile_defeats(&mut w), [A]);
    let sim = restore(&s);
    let dead = PlayerView::from_simulator(&sim, A).unwrap().live_score();
    assert_eq!(
        (
            dead.cities,
            dead.foreign_conversions,
            dead.great_people,
            dead.beliefs
        ),
        (0, 3, 1, 2)
    );
    assert!(
        dead.total()
            > PlayerView::from_simulator(&sim, B)
                .unwrap()
                .live_score()
                .total()
    );
    assert_eq!(lifecycle::evaluate_victory(sim.state()).unwrap().winner, B);
}

#[test]
fn future_repeats_and_history_add_to_prior_era_points_once() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let r = stock_rules();
    let tech = r.techs.iter().find(|t| t.repeatable).unwrap();
    let civic = r.civics.iter().find(|c| c.repeatable).unwrap();
    let techs = w.state().technology_node(tech).prereqs;
    let civics = w.state().civic_node(civic).prereqs;
    let p = w.player_mut(B).unwrap();
    p.set_techs(techs);
    p.set_civics(civics);

    let base = lifecycle::live_score(r, w.state(), B);
    let first = ages::Moment::First(MomentKey::FirstShip);
    ages::record(&mut w, B, first);
    ages::advance(&mut w, Era::Classical);
    ages::record(&mut w, B, first);
    assert_eq!(
        lifecycle::live_score(r, w.state(), B).total(),
        base.total() + 3
    );
    w.set_world_era(Era::Future);
    for n in 1..=3 {
        w.player_mut(B).unwrap().set_current_tech(Some(tech.kind));
        w.player_mut(B).unwrap().set_current_civic(Some(civic.kind));
        assert_eq!(
            progression::credit_science(&mut w, B, 260000),
            Some(tech.kind)
        );
        assert_eq!(
            progression::credit_culture(&mut w, B, 350000),
            Some(civic.kind)
        );
        let score = lifecycle::live_score(r, w.state(), B);
        assert_eq!(score.technologies, base.technologies + n);
        assert_eq!(score.civics, base.civics + n);
        assert_eq!(
            score.total() - score.era_score as i32,
            base.total() - base.era_score as i32 + 5 * n as i32
        );
    }
    assert_eq!(
        PlayerView::from_simulator(&restore(&s), B)
            .unwrap()
            .victory_score(),
        lifecycle::live_score(r, &s, B).total()
    );
}

#[test]
fn tied_scores_and_cultural_claims_resolve_in_registration_order() {
    let base = duel();
    // Qin has a civic and a historic moment. Trajan has two technologies.
    // Different raw counts do not resolve the 4-4 tie. On a shared signal
    // the first team's Culture row can precede the second team's Score row.
    for (extra, host, winner, kind) in [
        (false, B, A, VictoryKind::Score),
        (false, A, A, VictoryKind::Score),
        (true, A, A, VictoryKind::Culture),
        (true, B, B, VictoryKind::Score),
    ] {
        let mut s = base.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(500);
        w.set_active_player(last_seat(&base));
        w.set_met(A, B);
        for id in [A, B] {
            w.player_mut(id).unwrap().ages.era_score = 0;
        }
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Mining.index());
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Archery.index());
        w.player_mut(B)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::CodeOfLaws.index());
        ages::record(&mut w, B, ages::Moment::Village);
        if extra {
            ages::record(&mut w, B, ages::Moment::Village);
        }
        let rival = if host == A { B } else { A };
        w.player_mut(rival).unwrap().set_lifetime_culture(10_000);
        w.player_mut(rival).unwrap().tourism.departed = 1;
        let p = w.player_mut(host).unwrap();
        p.tourism.from.resize(2, Default::default());
        p.tourism.from[rival.index()].visitors = 1;
        let mut sim = restore(&s);
        assert_eq!(
            PlayerView::from_simulator(&sim, A).unwrap().victory_score(),
            4
        );
        assert_eq!(
            PlayerView::from_simulator(&sim, B).unwrap().victory_score(),
            4 + i32::from(extra)
        );
        let report = sim.trace_decision(last_seat(&s), Command::EndTurn).unwrap();
        assert_eq!(
            sim.state().victory(),
            Some(Victory {
                winner,
                kind,
                turn: 501
            })
        );
        assert_eq!(
            report
                .iter()
                .filter(|e| matches!(e, c6_sim::Observation::VictoryAchieved { .. }))
                .count(),
            1
        );
    }
}
