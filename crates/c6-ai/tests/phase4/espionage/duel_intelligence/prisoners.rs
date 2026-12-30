//! Default Duel with the parent module's staged civics, contact and spies.
//! Both seats play through travel, mission and negotiation by command.
use super::*;
use c6_core::StockRng;
use c6_core::{DistrictKind, UnitKind};
use c6_sim::diplomacy::deals::Order::{Accept, Offer};
use c6_sim::state::{
    UnitInstance,
    diplomacy::Payment,
    espionage::{Assignment, Escape, Station},
};

fn recruit(w: &mut WorldMut<'_>, actor: PlayerId) {
    let home = capital(w.state(), actor);
    economy::complete_item(w, home, ProductionItem::Unit(UnitKind::Spy));
}

fn slot(sim: &Simulator, owner: PlayerId, index: u16) -> usize {
    let p = sim.state().players().get(owner).unwrap();
    let mut start = 0;
    loop {
        let (i, member) = p.next_unit_instance(start).unwrap();
        if member == UnitInstance::Spy(index) {
            return i;
        }
        start = i + 1;
    }
}

fn order(i: u16, mission: Mission) -> Command {
    Command::Espionage(Order::Operate { spy: i, mission })
}

fn exchange() -> Command {
    let item = Payment {
        captives: vec![0],
        ..Default::default()
    };
    Command::Deal(Offer {
        to: B,
        terms: Terms {
            give: item.clone(),
            request: item,
            ..Default::default()
        },
    })
}

fn command(sim: &mut Simulator, cmd: Command) {
    let actor = sim.state().active_player();
    let mut checkpoint = restore(sim.state());
    let result = sim.execute(actor, cmd.clone()).unwrap();
    assert_eq!(checkpoint.execute(actor, cmd).unwrap(), result);
    assert!(sim.state() == checkpoint.state());
}

// Only choose the gameplay stream before the activating EndTurn. The number
// of preceding border and round-wrap draws need not be baked into the test.
fn activation(s: &Simulator, owner: PlayerId, outcome: Outcome) -> Simulator {
    for seed in 0..128 {
        let mut state = s.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_gameplay_rng(StockRng::from_seed(seed));
        let mut branch = Simulator::from_snapshot(state.clone());
        branch
            .execute(state.active_player(), Command::EndTurn)
            .unwrap();
        assert_eq!(branch.state().active_player(), owner);
        if view(&branch, owner)
            .player()
            .espionage
            .missions()
            .iter()
            .any(|m| m.mission == Mission::FomentUnrest && m.initial == outcome)
        {
            let mut live = restore(&state);
            command(&mut live, Command::EndTurn);
            return live;
        }
    }
    panic!("expected {outcome:?}");
}

#[test]
fn exposed_agent_and_direct_interception_trade_back_after_round_wrap() {
    let r = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for owner in [A, B] {
        recruit(&mut w, owner);
        let spare = r
            .civics
            .iter()
            .find(|c| c.grants_spy && !w.state().players().get(owner).unwrap().has_civic(c.kind))
            .unwrap();
        w.edit_player_facts(owner, |facts| facts.civics.insert(spare.kind.index()));
    }
    let mut sim = restore(&state);
    for (owner, host) in [(A, B), (B, A)] {
        until(&mut sim, 1, owner);
        dispatch(&mut sim, owner, host);
    }
    for owner in [A, B] {
        until(&mut sim, 8, owner);
        sim.execute(owner, order(1, Mission::Counterspy)).unwrap();
        sim.execute(owner, operate(Mission::FomentUnrest)).unwrap();
    }
    let last = sim
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    until(&mut sim, 15, last);
    let mut sim = activation(&sim, A, Outcome::SuccessMustEscape);
    let original = slot(&sim, A, 0);
    assert_eq!(sim.obligations(A).first(), Some(&Obligation::EscapeSpy(0)));
    assert_eq!(view(&sim, A).player().espionage.missions()[0].level, 2);
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_gameplay_rng(
        (0..10000)
            .map(StockRng::from_seed)
            .find(|&seed| {
                let mut rng = seed;
                rng.below(1);
                (135..181).contains(&rng.below(216))
            })
            .unwrap(),
    );
    sim = restore(&state);
    command(
        &mut sim,
        Command::Espionage(Order::Escape {
            spy: 0,
            route: DistrictKind::CityCenter,
        }),
    );
    assert_eq!(
        view(&sim, A).player().espionage.missions()[0].escape,
        Some(Outcome::SuccessCaptured)
    );
    assert!(view(&sim, B).player().espionage.missions().is_empty());
    assert_eq!(agent(&sim, A).captured_by, Some(B));
    sim = activation(&sim, B, Outcome::Captured);
    let guard = view(&sim, A).player().espionage.spies[1].unwrap();
    assert_eq!(guard.choices.count(), 3);
    assert!(guard.station.unwrap().assignment.is_none());
    assert_eq!(
        view(&sim, A).player().espionage.missions()[1].mission,
        Mission::Counterspy
    );
    assert_eq!(view(&sim, A).player().espionage.missions()[1].level, 1);
    assert_eq!(
        view(&sim, B).player().espionage.spies[1]
            .unwrap()
            .choices
            .count(),
        0
    );
    for (owner, host) in [(A, B), (B, A)] {
        let p = view(&sim, owner).player();
        assert!(p.captives_held_by(host).eq([0]));
        assert_eq!(
            p.espionage.occupied_slots(),
            espionage::capacity(r, sim.state(), p) - 1
        );
        assert!(!p.unit_instances().any(|u| u == UnitInstance::Spy(0)));
    }
    until(&mut sim, 17, A);
    let promotion = c6_core::PromotionKind::new(guard.choices.iter_ones().next().unwrap() as u16);
    command(
        &mut sim,
        Command::Espionage(Order::Promote { spy: 1, promotion }),
    );
    command(&mut sim, exchange());
    let mut stale = restore(sim.state());
    command(
        &mut stale,
        Command::Espionage(Order::Release { owner: B, spy: 0 }),
    );
    until(&mut stale, 17, B);
    let accept = Command::Deal(Accept { from: A });
    assert!(stale.execute(B, accept.clone()).is_err());
    assert_eq!(agent(&stale, A).captured_by, Some(B));
    until(&mut sim, 17, B);
    command(&mut sim, accept);
    for owner in [A, B] {
        let spy = agent(&sim, owner);
        assert_eq!(spy.station.unwrap().city, capital(sim.state(), owner));
        assert_eq!(spy.captured_by, None);
        assert_eq!(spy.choices.count(), 0);
        assert_eq!(view(&sim, owner).player().espionage.occupied_slots(), 2);
        assert!(view(&sim, owner).player().off_map_spies().is_empty());
    }
    assert_eq!(slot(&sim, A, 0), original);
    until(&mut sim, 18, A);
    command(&mut sim, operate(Mission::Counterspy));
}

fn imprison(w: &mut WorldMut<'_>, owner: PlayerId, i: usize, jailer: PlayerId) {
    w.edit_spies(owner, |v| {
        let spy = v[i].as_mut().unwrap();
        spy.station = None;
        spy.captured_by = Some(jailer);
    });
}

#[test]
fn destruction_returns_in_prison_order_and_leaves_indefinite_capacity_records() {
    let r = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, A);
    for i in [1, 0] {
        imprison(&mut w, A, i, B);
    }
    imprison(&mut w, B, 0, A);
    let sim = restore(&state);
    assert!(view(&sim, A).player().captives_held_by(B).eq([1, 0]));
    let mut w = state.world_mut(&mut context);
    let city = capital(w.state(), B);
    w.transfer_city(city, A);
    assert!(lifecycle::reconcile_defeats(&mut w).contains(&B));
    let mut sim = restore(&state);
    assert!(slot(&sim, A, 1) < slot(&sim, A, 0));
    assert_eq!(
        agent(&sim, A).station.unwrap().city,
        capital(sim.state(), A)
    );
    assert_eq!(view(&sim, A).player().espionage.occupied_slots(), 4);
    let mut w = state.world_mut(&mut context);
    w.transfer_city(city, B);
    w.edit_spies(A, |agents| agents[1] = None);
    let home = capital(w.state(), A);
    assert!(economy::can_produce(r, w.state(), home, ProductionItem::Unit(UnitKind::Spy)).is_err());
    assert_eq!(
        w.state()
            .players()
            .get(B)
            .unwrap()
            .espionage
            .occupied_slots(),
        1
    );
    assert!(w.state().players().get(B).unwrap().espionage.spies[0].is_none());
    espionage::settle(&mut w, A);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .espionage
            .occupied_slots(),
        3
    );
    imprison(&mut w, A, 0, B);
    w.set_active_player(B);
    sim = restore(&state);
    command(
        &mut sim,
        Command::Espionage(Order::Release { owner: A, spy: 0 }),
    );
    assert_eq!(view(&sim, A).player().espionage.occupied_slots(), 2);
}

#[test]
fn simultaneous_escapes_follow_replacement_slots_before_and_after_restoration() {
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, A);
    imprison(&mut w, A, 0, B);
    w.set_active_player(B);
    let mut sim = restore(&state);
    command(
        &mut sim,
        Command::Espionage(Order::Release { owner: A, spy: 0 }),
    );
    assert!(slot(&sim, A, 1) < slot(&sim, A, 0));
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let target = capital(w.state(), B);
    w.set_active_player(A);
    w.edit_spies(A, |agents| {
        for (i, agent) in agents.iter_mut().flatten().enumerate() {
            agent.station = Some(Station {
                city: target,
                owner: B,
                assignment: Some(Assignment {
                    mission: [Mission::FomentUnrest, Mission::NeutralizeGovernor][i],
                    completes: 1,
                    siphon: 0,
                }),
            });
            agent.escape = Some(Escape::FailedMission);
        }
    });
    let mut sim = restore(&state);
    assert_eq!(
        &sim.obligations(A)[..2],
        &[Obligation::EscapeSpy(1), Obligation::EscapeSpy(0)]
    );
    command(
        &mut sim,
        Command::Espionage(Order::Escape {
            spy: 1,
            route: DistrictKind::CityCenter,
        }),
    );
    assert_eq!(sim.obligations(A)[0], Obligation::EscapeSpy(0));
}

fn second_roman_city() -> GameState {
    let r = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let old = capital(w.state(), A);
    let center = w.state().cities().get(old).unwrap().plot;
    let b = w.state().board();
    let site = b
        .geometry()
        .neighborhood(center, 7)
        .find(|&p| {
            b.geometry().distance(center, p) >= 4
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    let settler = spawn_at(&mut w, A, UnitKind::Settler, site);
    lifecycle::can_found_city(r, w.state(), A, settler).unwrap();
    let mut sim = restore(&state);
    command(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Ostia".into(),
        }),
    );
    sim.snapshot()
}

#[test]
fn exchange_uses_current_capital_and_a_capitalless_recipient_stays_in_prison() {
    let mut state = second_roman_city();
    let mut context = c6_sim::SimRuntime::setup();
    let old = capital(&state, A);
    let other = state.players().get(A).unwrap().cities[1];
    let mut w = state.world_mut(&mut context);
    imprison(&mut w, A, 0, B);
    imprison(&mut w, B, 0, A);
    recruit(&mut w, A);
    let mut sim = restore(&state);
    command(&mut sim, order(1, Mission::Counterspy));
    command(&mut sim, exchange());
    for transfer in [true, false] {
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        if transfer {
            w.transfer_city(old, B)
        } else {
            w.remove_city(old).unwrap();
        }
        w.set_active_player(B);
        c6_sim::visibility::refresh_all(&mut w);
        let mut branch = restore(&state);
        command(&mut branch, Command::Deal(Accept { from: A }));
        assert_eq!(
            agent(&branch, B).station.unwrap().city,
            capital(branch.state(), B)
        );
        if transfer {
            assert_eq!(capital(branch.state(), A), other);
            for spy in view(&branch, A).player().espionage.spies.iter().flatten() {
                assert_eq!(
                    spy.station,
                    Some(Station {
                        city: other,
                        owner: A,
                        assignment: None
                    })
                );
            }
        } else {
            assert!(capital(branch.state(), A).is_none());
            assert_eq!(agent(&branch, A).captured_by, Some(B));
            assert!(view(&branch, A).player().espionage.spies[1].is_none());
        }
    }
}

#[test]
fn first_live_listener_supplies_the_level_even_when_a_senior_agent_was_released() {
    let mut state = second_roman_city();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, B);
    w.edit_spies(B, |v| {
        let spy = v[0].as_mut().unwrap();
        spy.rank = 2;
        for promotion in stock_rules()
            .promotions
            .iter()
            .filter(|p| p.spy.is_some())
            .take(2)
        {
            spy.promotions.insert(promotion.kind.index());
        }
    });
    imprison(&mut w, B, 0, A);
    let mut sim = restore(&state);
    command(
        &mut sim,
        Command::Espionage(Order::Release { owner: B, spy: 0 }),
    );
    assert!(slot(&sim, B, 1) < slot(&sim, B, 0));
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(B);
    let cities = w.state().players().get(A).unwrap().cities.clone();
    w.edit_spies(B, |v| {
        for (i, spy) in v.iter_mut().flatten().enumerate() {
            spy.station = Some(Station {
                city: cities[i],
                owner: A,
                assignment: None,
            });
        }
    });
    let mut sim = restore(&state);
    command(&mut sim, order(0, Mission::ListeningPost));
    assert_eq!(
        view(&sim, B)
            .has_met(A)
            .then(
                || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), B, A).level()
            ),
        Some(2)
    );
    command(&mut sim, order(1, Mission::ListeningPost));
    assert_eq!(
        view(&sim, B)
            .has_met(A)
            .then(
                || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), B, A).level()
            ),
        Some(1)
    );
    command(&mut sim, Command::Espionage(Order::Recall { spy: 1 }));
    assert_eq!(
        view(&sim, B)
            .has_met(A)
            .then(
                || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), B, A).level()
            ),
        Some(2)
    );
}

#[test]
fn deal_binds_the_citizen_and_returns_only_the_first_matching_prison_record() {
    use c6_sim::state::intelligence::CitizenId;
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, B);
    imprison(&mut w, B, 1, A);
    imprison(&mut w, B, 0, A);
    w.edit_spies(B, |agents| {
        for a in agents.iter_mut().flatten() {
            a.citizen = Some(CitizenId(7));
        }
        agents[1].as_mut().unwrap().rank = 2;
    });
    let mut sim = restore(&state);
    let offer = |captives| {
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                give: Payment {
                    captives,
                    gold: 3,
                    ..Default::default()
                },
                ..Default::default()
            },
        })
    };
    assert!(sim.execute(A, offer(vec![0, 1])).is_err());
    command(&mut sim, offer(vec![0]));
    until(&mut sim, 1, B);
    let mut stale = sim.snapshot();
    stale.world_mut(&mut context).edit_spies(B, |agents| {
        for a in agents.iter_mut().flatten() {
            a.citizen = Some(CitizenId(8));
        }
    });
    let mut stale = restore(&stale);
    let before = stale.snapshot();
    assert!(stale.execute(B, Command::Deal(Accept { from: A })).is_err());
    assert!(stale.state() == &before);
    command(&mut sim, Command::Deal(Accept { from: A }));
    let p = view(&sim, B).player();
    assert!(p.espionage.spies[0].is_none());
    let returned = p.espionage.spies[1].unwrap();
    assert_eq!(returned.rank, 2);
    assert_eq!(returned.station.unwrap().city, p.capital);
    assert_eq!(p.espionage.occupied_slots(), 1);
    assert!(p.off_map_spies().is_empty());
}
