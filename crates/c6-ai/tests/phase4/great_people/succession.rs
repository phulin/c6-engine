//! Staged race balances on the README Duel. Compare commands on both
//! sides of a binary checkpoint, including the synchronized random stream.
use super::*;
use c6_rules::{Age, DistrictRole};
use c6_sim::{
    MatchConfig, MovementOrder, UnitOrder,
    progression::{ages, works},
};

fn duel() -> GameState {
    let mut s = Simulator::new_stock_with_leaders(
        MatchConfig::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for actor in [A, B] {
        let settler = *w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == i.settler)
            .unwrap();
        let plot = lifecycle::can_found_city(r, w.state(), actor, settler).unwrap();
        lifecycle::apply_found_city(r, i, &mut w, actor, settler, plot, String::new());
        w.player_mut(actor)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Prince));
    }
    s
}

fn replay(s: GameState, commands: &[Command]) -> Simulator {
    let bytes = bincode::serialize(&s).unwrap();
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
        .with_runtime_verification(true);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for cmd in commands {
        let actor = sim.state().active_player();
        let expected = sim.execute(actor, cmd.clone()).unwrap();
        let actual = replay.execute(actor, cmd.clone()).unwrap();
        assert_eq!(actual.events, expected.events);
        assert_eq!(sim.state(), replay.state());
    }
    sim
}

fn wrap(mut s: GameState) -> Simulator {
    let last = s
        .players()
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap();
    s.world_mut(&mut DeltaLog::new()).set_active_player(last);
    replay(s, &[Command::EndTurn])
}

#[test]
fn qin_passes_to_rome_before_the_medieval_countdown_expires() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Era::Classical);
    w.set_turn(120);
    w.schedule_era_transition(121);
    w.set_active_player(B);
    let china = w.state().players().get(B).unwrap().capital;
    w.add_city_building(china, i.library);
    w.change_person_points(A, G::Scientist, 4800);
    w.change_person_points(B, G::Scientist, 5900);
    settle_great_people(r, i, &mut w, B);
    let normal = ages::thresholds(w.state().players().get(A).unwrap()).0;
    w.edit_age(A, |a| a.era_score = normal - 1);
    let first = w.state().great_people().offer(G::Scientist).unwrap();
    assert_eq!(first.claimant, Some(B));
    let sim = replay(s, &[Command::GreatPerson(Pass(first.person))]);
    let held = choice(&sim, A, G::Scientist).unwrap();
    assert_eq!((held.points_cost, held.claimed_by_you), (48, true));
    assert_eq!(choice(&sim, B, G::Scientist).unwrap().faith_cost, None);
    let sim = wrap(sim.snapshot());
    let s = sim.state();
    assert_eq!(s.world_era(), Era::Medieval);
    let a = s.players().get(A).unwrap();
    assert_eq!((a.ages.age, a.ages.era_start_score), (Age::Normal, normal));
    assert_eq!(a.gp_points[G::Scientist as usize], 0);
    let next = choice(&sim, A, G::Scientist).unwrap();
    assert_ne!(next.person, first.person);
    assert_eq!(
        (next.person.definition().unwrap().era, next.points_cost),
        (Era::Classical, 60)
    );
    let past = s.great_people().past.last().unwrap();
    assert_eq!(
        (past.person, past.turn, past.recipient.unwrap().0),
        (first.person, 121, A)
    );
}

#[test]
fn successive_patronage_in_the_information_era_draws_the_last_singleton_only_once() {
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Era::Information);
    w.player_mut(A).unwrap().set_gold(3_000_000);
    w.player_mut(B).unwrap().set_faith(3_000_000);
    let mut seen = Vec::new();
    for (turn, actor) in [A, B, A, B].into_iter().enumerate() {
        s.world_mut(&mut log).set_active_player(actor);
        let offer = s.great_people().offer(G::Merchant).unwrap();
        assert!(!seen.contains(&offer.person));
        seen.push(offer.person);
        let era = offer.person.definition().unwrap().era;
        assert_eq!(
            (era, offer.cost),
            if turn == 0 {
                (Era::Classical, 60)
            } else {
                (Era::Information, 1320)
            }
        );
        let old = s.players().get(actor).unwrap();
        let (payment, previous, cost) = if actor == A {
            (Gold, old.gold, 200 + 15 * offer.cost)
        } else {
            (Faith, old.faith, 150 + 10 * offer.cost)
        };
        let calls = s.rng().gameplay.call_count();
        let mut sim = replay(s, &[Command::GreatPerson(Patronize(offer.person, payment))]);
        assert_eq!(
            sim.state().rng().gameplay.call_count() - calls,
            u32::from(turn < 3)
        );
        let p = sim.state().players().get(actor).unwrap();
        assert_eq!(
            previous - if actor == A { p.gold } else { p.faith },
            i64::from(cost) * 100
        );
        let (_, unit) = sim
            .state()
            .great_people()
            .past
            .last()
            .unwrap()
            .recipient
            .unwrap();
        assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
        let before = sim.snapshot();
        assert!(
            sim.execute(actor, Command::GreatPerson(Recruit(offer.person)))
                .is_err()
        );
        assert_eq!(sim.state(), &before);
        s = before;
    }
    let sim = replay(s, &[]);
    for actor in [A, B] {
        assert!(choice(&sim, actor, G::Merchant).is_none());
    }
}

#[test]
fn gold_bought_engineer_waits_for_refresh_transfers_then_retires_in_the_host_city() {
    let mut s = duel();
    let (_, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let capital = w.state().players().get(A).unwrap().capital;
    let target = PlotId::new(498);
    let settler = spawn_at(&mut w, A, i.settler, target);
    let host = lifecycle::apply_found_city(
        stock_rules().0,
        i,
        &mut w,
        A,
        settler,
        target,
        "Ostia".into(),
    );
    let person = individuals().find(|(_, d)| d.key == "bi_sheng").unwrap().0;
    w.edit_great_people(|g| g.current[G::Engineer as usize].as_mut().unwrap().person = person);
    w.player_mut(A).unwrap().set_gold(200000);
    let mut sim = replay(s, &[Command::GreatPerson(Patronize(person, Gold))]);
    let (_, unit) = sim
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap();
    let transfer = Command::Movement(MovementOrder::TransferToCity { unit, to: target });
    let activate = Command::Unit(UnitOrder::ActivateGreatPerson { unit });
    assert!(sim.execute(A, transfer.clone()).is_err());
    assert!(sim.execute(A, activate.clone()).is_err());
    let sim = wrap(sim.snapshot());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_transfer_destinations(unit)
            .any(|p| p == target)
    );
    let sim = replay(sim.snapshot(), &[transfer]);
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_activate_great_person(unit)
    );
    let sim = wrap(sim.snapshot());
    let sim = replay(sim.snapshot(), &[activate]);
    assert!(sim.state().units().get(unit).is_none());
    assert_eq!(
        sim.state()
            .cities()
            .get(capital)
            .unwrap()
            .engineers
            .districts,
        0
    );
    assert_eq!(
        sim.state().cities().get(host).unwrap().engineers.districts,
        1
    );
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .tech_boosts
            .contains(i.printing.index())
    );
}

#[test]
fn retirement_and_authorship_check_the_entire_escort_formation() {
    let (_, i) = stock_rules();
    for class in [G::Engineer, G::Writer] {
        let (mut sim, (guard, extra)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 15);
            settle_great_people(stock_rules().0, i, w, A);
            if class == G::Engineer {
                let person = individuals().find(|(_, d)| d.key == "bi_sheng").unwrap().0;
                w.edit_great_people(|g| {
                    g.current[class as usize].as_mut().unwrap().person = person
                });
            }
            let cost = w.state().great_people().offer(class).unwrap().cost;
            w.change_person_points(A, class, cost * 100);
            w.set_terrain(plot(1), Terrain::Coast, false);
            spawn(w, A, i.trader, 2);
            spawn(w, A, i.great_admiral, 2);
            (spawn(w, A, i.warrior, 2), spawn(w, A, i.warrior, 2))
        });
        let offer = choice(&sim, A, class).unwrap();
        perform(&mut sim, A, Recruit(offer.person));
        let unit = sim
            .state()
            .great_people()
            .past
            .last()
            .unwrap()
            .recipient
            .unwrap()
            .1;
        let available = |sim: &Simulator| {
            if class == G::Writer {
                works::creation(sim.rules(), sim.state(), A, unit).is_some()
            } else {
                PlayerView::from_simulator(sim, A)
                    .unwrap()
                    .can_activate_great_person(unit)
            }
        };
        assert!(available(&sim), "{class:?}");
        let mut state = sim.snapshot();
        state
            .world_mut(&mut DeltaLog::new())
            .link_escort(guard, unit);
        let sim = replay(state, &[]);
        assert!(!available(&sim));
        let mut state = sim.snapshot();
        state.world_mut(&mut DeltaLog::new()).remove_unit(extra);
        assert!(available(&replay(state, &[])));
    }
}

#[test]
fn inland_qin_needs_a_navigable_site_and_the_newest_district_wins_fallback() {
    let (r, _) = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let c = found(w, A, 2);
        found(w, A, 9);
        found(w, B, 16);
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(Leader::QinShiHuang));
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.player_mut(A).unwrap().set_gold(110000);
        c
    });
    let person = choice(&sim, A, G::Admiral).unwrap().person;
    let before = sim.snapshot();
    assert!(
        sim.execute(A, Command::GreatPerson(Patronize(person, Gold)))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
    let mut s = before;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_terrain(plot(10), Terrain::Coast, false);
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Canal)
        .unwrap()
        .kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind,
            plot: plot(3),
        },
    );
    w.change_person_points(A, G::Admiral, 6000);
    let sim = replay(s, &[Command::GreatPerson(Recruit(person))]);
    let unit = sim
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(3));
    let sim = replay(
        sim.snapshot(),
        &[Command::Movement(MovementOrder::MoveUnit {
            unit,
            to: plot(2),
        })],
    );
    let sim = replay(
        sim.snapshot(),
        &[Command::Movement(MovementOrder::TransferToCity {
            unit,
            to: plot(9),
        })],
    );
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(9));
}

#[test]
fn simultaneous_port_candidates_break_population_ties_by_district_order() {
    let (r, i) = stock_rules();
    let (sim, older_city) = scenario(&[PlayerKind::Major; 2], |w| {
        let capital = found(w, A, 2);
        let second = found(w, A, 9);
        found(w, B, 16);
        for (city, x) in [(second, 10), (capital, 3)] {
            w.set_terrain(plot(x), Terrain::Coast, false);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: i.harbor,
                    plot: plot(x),
                },
            );
        }
        w.player_mut(A).unwrap().set_gold(110000);
        capital
    });
    let person = choice(&sim, A, G::Admiral).unwrap().person;
    for (population, expected) in [(1, 10), (2, 3)] {
        let mut s = sim.snapshot();
        s.world_mut(&mut DeltaLog::new())
            .edit_city(older_city, |c| c.population = population);
        let sim = replay(s, &[Command::GreatPerson(Patronize(person, Gold))]);
        let unit = sim.state().great_people().past[0].recipient.unwrap().1;
        assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(expected));
    }
}

#[test]
fn pillaging_qins_canal_closes_the_site_but_leaves_the_city_open_to_admirals() {
    let (r, i) = stock_rules();
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, A, 9);
        found(w, B, 16);
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(Leader::QinShiHuang));
        w.set_terrain(plot(10), Terrain::Coast, false);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == DistrictRole::Canal)
            .unwrap()
            .kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind,
                plot: plot(3),
            },
        );
        let id = w.state().board().district(plot(3)).unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        spawn(w, A, i.great_admiral, 9)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_transfer_destinations(unit).collect::<Vec<_>>(),
        [plot(2)]
    );
    let sim = replay(
        sim.snapshot(),
        &[Command::Movement(MovementOrder::TransferToCity {
            unit,
            to: plot(2),
        })],
    );
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(2));
}
