use super::*;
use c6_sim::espionage::MissionDetail;
use c6_sim::state::espionage::{NoticeKind, SpyNotice};

fn detail(sim: &Simulator, mission: Mission) -> Option<MissionDetail> {
    let (rules, ids) = stock_rules();
    let detached = PlayerView::new(rules, ids, sim.state(), sim.runtime(), A).unwrap();
    let brief = view(sim, A).spy_mission_briefing(0, mission);
    assert_eq!(brief, detached.spy_mission_briefing(0, mission));
    brief?.detail
}

fn resolve(sim: &Simulator, roll: u32) -> Simulator {
    let mut state = sim.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = roll_seed(roll..roll + 1);
    let (next, _) = advance(state, completion(sim));
    restore(next.state())
}

#[test]
fn activity_shows_completed_sites_and_only_our_first_assignment_under_fog() {
    let ids = stock_rules().1;
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    district(&mut w, ids.campus);
    let city = capital(w.state(), B);
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    let v = view(&sim, A);
    let rows: Vec<_> = v.spy_city_activity().collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].owner, A);
    assert_eq!(rows[1].city, city);
    assert_eq!(rows[1].districts.len(), 2);
    assert!(rows[1].districts.iter().all(|d| d.assignment.is_none()));
    assert!(!v.is_visible(state.cities().get(city).unwrap().plot));
    assert!(v.city_intelligence(city).is_none());
    assert_eq!(detail(&sim, Mission::GainSources), None);
    until(&mut sim, 8, A);
    assert_eq!(
        detail(&sim, Mission::GainSources),
        Some(MissionDetail::Sources {
            bonus: 2,
            turns: 24
        })
    );
    sim.execute(A, operate(Mission::GainSources)).unwrap();
    let mut sim = resolve(&sim, 0);
    sim.execute(A, operate(Mission::ListeningPost)).unwrap();
    let sim = restore(sim.state());
    let activity = view(&sim, A);
    let row = activity.spy_city_activity().nth(1).unwrap();
    assert_eq!(row.sources_remaining, 24);
    assert_eq!(
        row.districts[0].assignment,
        Some((0, Mission::ListeningPost))
    );
    assert_eq!(row.districts[1].assignment, None);
    let host = view(&sim, B);
    let home = host.spy_city_activity().next().unwrap();
    assert_eq!(home.sources_remaining, 0);
    assert!(home.districts.iter().all(|d| d.assignment.is_none()));
    assert!(host.spy_notices().is_empty());
}

#[test]
fn direct_theft_reports_the_amount_but_the_escape_signal_only_reports_the_getaway() {
    let ids = stock_rules().1;
    let mut state = setup();
    district(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        ids.commercial_hub,
    );
    let city = capital(&state, B);
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    until(&mut sim, 7, A);
    let Some(MissionDetail::Gold(estimate)) = detail(&sim, Mission::SiphonFunds) else {
        panic!()
    };
    assert_eq!(
        estimate,
        (economy::city_yields(sim.rules(), sim.state(), city).gold / 100 + 1) * 8
    );
    sim.execute(A, operate(Mission::SiphonFunds)).unwrap();
    until(&mut sim, 14, A);
    let amount = agent(&sim, A).station.unwrap().assignment.unwrap().siphon;
    let direct = resolve(&sim, 215);
    assert_eq!(
        view(&direct, B).spy_notices(),
        &[SpyNotice {
            city,
            turn: 15,
            kind: NoticeKind::FundsLost(amount)
        }]
    );
    assert_eq!(
        view(&direct, A).spy_notices(),
        &[SpyNotice {
            city,
            turn: 15,
            kind: NoticeKind::FundsSiphoned {
                citizen: agent(&sim, A).citizen,
                amount
            }
        }]
    );
    let exposed = resolve(&sim, 108);
    assert!(view(&exposed, B).spy_notices().is_empty());
    assert!(view(&exposed, A).spy_notices().is_empty());
    let mut state = exposed.snapshot();
    *state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = (0..10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&r| {
            let mut rng = r;
            rng.below(3);
            rng.below(216) >= 206
        })
        .unwrap();
    let mut sim = restore(&state);
    sim.execute(
        A,
        Command::Espionage(Order::Escape {
            spy: 0,
            route: ids.city_center,
        }),
    )
    .unwrap();
    let sim = restore(sim.state());
    assert_eq!(
        view(&sim, B).spy_notices(),
        &[SpyNotice {
            city,
            turn: 15,
            kind: NoticeKind::EnemyEscaped
        }]
    );
    assert_eq!(
        sim.state().cities().get(city).unwrap().siphoned_gold,
        amount
    );
}

#[test]
fn direct_interception_links_the_jailer_to_the_citizen_until_release() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    let name = agent(&sim, A).citizen;
    let mission = Mission::FomentUnrest;
    assert_eq!(detail(&sim, mission), Some(MissionDetail::Loyalty(-20)));
    sim.execute(A, operate(mission)).unwrap();
    let success = resolve(&sim, 215);
    assert_eq!(
        view(&success, B).spy_notices()[0].kind,
        NoticeKind::EnemyOperation(mission)
    );
    let lost = resolve(&sim, 0);
    assert_eq!(
        view(&lost, B).spy_notices()[0].kind,
        NoticeKind::EnemyKilled {
            owner: A,
            mission: Some(mission)
        }
    );
    assert!(view(&lost, B).captured_spies(A).next().is_none());
    let captured = resolve(&sim, 10);
    assert_eq!(
        view(&captured, B).captured_spies(A).collect::<Vec<_>>(),
        [(0, name)]
    );
    let notice = SpyNotice {
        turn: 16,
        city: capital(sim.state(), B),
        kind: NoticeKind::EnemyCaptured {
            owner: A,
            mission: Some(mission),
        },
    };
    assert_eq!(view(&captured, B).spy_notices(), &[notice]);
    let mut state = captured.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(B);
    let mut sim = restore(&state);
    sim.execute(B, Command::Espionage(Order::Release { owner: A, spy: 0 }))
        .unwrap();
    let sim = restore(sim.state());
    assert!(view(&sim, B).captured_spies(A).next().is_none());
    assert_eq!(view(&sim, B).spy_notices(), &[notice]);
    assert_eq!(agent(&sim, A).citizen, name);
    assert_eq!(
        agent(&sim, A).station.unwrap().city,
        capital(sim.state(), A)
    );
}

#[test]
fn tech_estimate_is_live_and_loss_of_the_last_target_sends_a_private_abort() {
    let ids = stock_rules().1;
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    district(&mut w, ids.campus);
    w.player_mut(B).unwrap().insert_tech(ids.writing);
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    let due = completion(&sim);
    let (mut sim, _) = advance(sim.snapshot(), due);
    let mission = Mission::StealTechBoost;
    assert_eq!(
        detail(&sim, mission),
        Some(MissionDetail::Technology {
            first: ids.writing,
            count: 1
        })
    );
    sim.execute(A, operate(mission)).unwrap();
    let success = resolve(&sim, 215);
    assert_eq!(
        view(&success, B).spy_notices()[0].kind,
        NoticeKind::BoostStolen(ids.writing)
    );
    assert_eq!(
        view(&success, A).spy_notices()[0].kind,
        NoticeKind::BoostAcquired {
            citizen: agent(&sim, A).citizen,
            tech: ids.writing
        }
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut context)
        .player_mut(A)
        .unwrap()
        .insert_tech(ids.writing);
    let (after, _) = advance(state, due + 1);
    let after = restore(after.state());
    assert_eq!(
        view(&after, A).spy_notices()[0].kind,
        NoticeKind::Aborted {
            citizen: agent(&sim, A).citizen,
            mission
        }
    );
    assert!(view(&after, B).spy_notices().is_empty());
    assert!(view(&after, A).spy_history().is_empty());
    assert_eq!(detail(&after, mission), None);
}

#[test]
fn guard_assistance_follows_the_host_report_and_never_names_the_intruder_to_a_third_seat() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 1, B);
    sim.execute(B, operate(Mission::Counterspy)).unwrap();
    let guard = agent(&sim, B).citizen;
    until(&mut sim, 8, A);
    let mission = Mission::FomentUnrest;
    sim.execute(A, operate(mission)).unwrap();
    let sim = resolve(&sim, 56); // Nine captures only with the posted guard.
    let host = view(&sim, B);
    assert_eq!(
        host.spy_notices()
            .iter()
            .map(|n| n.kind)
            .collect::<Vec<_>>(),
        [
            NoticeKind::EnemyCaptured {
                owner: A,
                mission: Some(mission)
            },
            NoticeKind::CounterspyAssisted {
                citizen: guard,
                mission
            }
        ]
    );
    assert!(view(&sim, C).spy_notices().is_empty());
    assert!(view(&sim, C).captured_spies(A).next().is_none());
    assert!(agent(&sim, B).station.unwrap().assignment.is_none());
}

#[test]
fn scandal_estimate_is_uncapped_and_alerts_only_the_displaced_delegation() {
    let mut state = setup();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .add_envoys(B, ZANZIBAR, 1);
    let mut sim = restore(&state);
    dispatch(&mut sim, A, ZANZIBAR);
    let (mut sim, _) = advance(sim.snapshot(), completion(&sim));
    let mission = Mission::FabricateScandal;
    assert_eq!(detail(&sim, mission), Some(MissionDetail::Envoys(3)));
    sim.execute(A, operate(mission)).unwrap();
    let lost = resolve(&sim, 10);
    assert_eq!(view(&lost, A).spy_history()[0].initial, Outcome::Killed);
    assert!(view(&lost, ZANZIBAR).captured_spies(A).next().is_none());
    let sim = resolve(&sim, 215);
    assert_eq!(
        view(&sim, B).spy_notices()[0].kind,
        NoticeKind::EnemyOperation(mission)
    );
    assert!(view(&sim, ZANZIBAR).spy_notices().is_empty());
    assert!(view(&sim, A).spy_notices().is_empty());
}

#[test]
fn conquest_diverts_the_traveler_and_expels_the_listener_at_different_times() {
    let (rules, ids) = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = capital(w.state(), A);
    let host = capital(w.state(), B);
    super::unit_activation::reserve_training_slot(&mut w, A);
    economy::complete_item(rules, &mut w, home, ProductionItem::Unit(ids.spy));
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    let (mut sim, _) = advance(sim.snapshot(), completion(&sim));
    sim.execute(A, operate(Mission::ListeningPost)).unwrap();
    sim.execute(
        A,
        Command::Espionage(Order::Dispatch { spy: 1, city: host }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(host, A);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .espionage
            .notices()
            .len(),
        1
    );
    let (sim, _) = advance(state, sim.state().turn() + 1);
    let sim = restore(sim.state());
    let notices = view(&sim, A).spy_notices();
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[0].city, host);
    assert!(matches!(
        notices[0].kind,
        NoticeKind::Fled {
            alliance: false,
            ..
        }
    ));
    assert_eq!(notices[1].city, home);
    assert!(matches!(notices[1].kind, NoticeKind::Diverted { .. }));
    assert_eq!(notices[0].turn + 1, notices[1].turn);
    assert_eq!(view(&sim, A).diplomatic_visibility(B), Some(0));
}
