use super::*;
use c6_core::{CivicKind, TechKind};
use c6_sim::progression;
use c6_sim::state::{income::CENT, reports::ResearchCompletion};

fn bid<K: Copy>(goal: K, value: i32) -> Bid<K> {
    Bid {
        goal,
        first: goal,
        value,
        scored: true,
        leaf: false,
    }
}

fn play(sim: &mut Simulator, me: PlayerId, driver: &mut NpcDriver, expected: ProgressionOrder) {
    let v = PlayerView::from_simulator(sim, me).unwrap();
    let decision = driver.decide_from_view(&v);
    assert_eq!(decision.command(), &Command::Progression(expected));
    sim.execute_decision(me, decision).unwrap();
}

#[test]
fn globalization_and_robotics_vote_before_synthetic_technocracy() {
    let r = stock_rules();
    let (start, me) = minor();
    let mut s = start.snapshot();
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let global = civic("globalization");
    let synthetic = civic("synthetic_technocracy");
    let robotics = r.techs.iter().find(|t| t.key == "robotics").unwrap().kind;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_player(me, |p| {
        p.research_reports.clear();
    });
    w.edit_player_facts(me, |p| {
        p.civics.insert(civic("social_media").index());
        p.civics.insert(CivicKind::CodeOfLaws.index());
    });
    w.edit_player(me, |p| {
        p.set_civic_queue(&[CivicKind::ForeignTrade, global, synthetic]);
        p.set_tech_queue(&[TechKind::Mining, TechKind::Writing]);
        // A minor has copied both follow-up discoveries at cost minus one.
        p.set_civic_progress_precise(synthetic.index(), (3000 * 120 - 100) * CENT);
        p.set_tech_progress_precise(robotics.index(), (2155 * 120 - 100) * CENT);
        p.set_civic_progress_precise(global.index(), (2880 * 120 - 100) * CENT);
    });

    assert!(progression::boost_civic(&mut w, me, global));
    let mut sim = Simulator::from_snapshot(s);
    let reports = &sim.state().players().get(me).unwrap().research_reports;
    assert_eq!(
        reports.iter().map(|r| r.completion).collect::<Vec<_>>(),
        [
            ResearchCompletion::Civic {
                player: me,
                civic: global
            },
            ResearchCompletion::Technology {
                player: me,
                tech: robotics
            },
            ResearchCompletion::Civic {
                player: me,
                civic: synthetic
            },
        ]
    );
    assert!(!reports[0].known.contains(synthetic.index()));
    assert!(reports[2].known.contains(synthetic.index()));
    let mut driver = NpcDriver::new();
    let pending = &mut driver.state.seat_mut(me).pending_research;
    pending.civics = vec![bid(synthetic, 50), bid(CivicKind::ForeignTrade, 40)];
    pending.techs = vec![(bid(TechKind::Writing, 5), 5)];
    let rng = sim.state().rng().gameplay;
    let push = |item, report| ProgressionOrder::QueueCivic {
        selection: ResearchSelection::Single(item),
        mode: ResearchMode::CivicCompletion { report },
    };
    // The first choice is already owned by the time the simulator
    // receives it. It remains behind the surviving front, twice.
    play(&mut sim, me, &mut driver, push(synthetic, 0));
    let mut cold = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    let mut other = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    for (sim, npc) in [(&mut sim, &mut driver), (&mut cold, &mut other)] {
        play(
            sim,
            me,
            npc,
            ProgressionOrder::ChooseTech {
                tech: TechKind::Writing,
            },
        );
        play(sim, me, npc, push(CivicKind::ForeignTrade, 2));
        let p = sim.state().players().get(me).unwrap();
        assert!(p.tech_queue().eq([TechKind::Writing]));
        assert!(p.civic_queue().eq([
            CivicKind::ForeignTrade,
            global,
            synthetic,
            synthetic,
            CivicKind::ForeignTrade
        ]));
        assert_eq!(sim.state().rng().gameplay, rng);
    }
    assert_eq!(sim.state(), cold.state());
    assert_eq!(driver.state(), other.state());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_player(me, |player| player.complete_civic(CivicKind::ForeignTrade));
    assert_eq!(state.players().get(me).unwrap().current_civic, None);
}

#[test]
fn fallback_draw_uses_original_pool_then_the_new_unlocks() {
    let (start, me) = minor();
    let mut s = start.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_player(me, |p| {
        p.research_reports.clear();
    });
    w.edit_player_facts(me, |p| {
        p.civics.insert(CivicKind::CodeOfLaws.index());
    });
    w.edit_player(me, |p| {
        p.set_current_civic(Some(CivicKind::ForeignTrade));
        p.complete_civic(CivicKind::Craftsmanship);
        p.complete_civic(CivicKind::StateWorkforce);
    });

    // The first roll selects index two, the entry that changes.
    *w.gameplay_rng() = c6_core::StockRng::from_seed(3);
    let mut sim = Simulator::from_snapshot(s);
    for (item, report) in [
        (CivicKind::GamesAndRecreation, 0),
        (CivicKind::StateWorkforce, 1),
    ] {
        let invalid = Command::Progression(ProgressionOrder::QueueCivic {
            selection: ResearchSelection::Single(item),
            mode: ResearchMode::CivicCompletion { report },
        });
        assert!(sim.execute(me, invalid).is_err());
    }
    let mut driver = NpcDriver::new();
    let mut rng = sim.state().rng().gameplay;
    let military = sim
        .rules()
        .civics
        .iter()
        .find(|c| c.key == "military_tradition")
        .unwrap()
        .kind;
    for (report, last) in [CivicKind::StateWorkforce, CivicKind::GamesAndRecreation]
        .into_iter()
        .enumerate()
    {
        let pool = [CivicKind::ForeignTrade, military, last];
        let item = pool[rng.draw_index(pool.len())];
        play(
            &mut sim,
            me,
            &mut driver,
            ProgressionOrder::QueueCivic {
                selection: ResearchSelection::Single(item),
                mode: ResearchMode::CivicCompletion { report },
            },
        );
        assert_eq!(sim.state().rng().gameplay, rng);
    }
}

#[test]
fn exclusive_vote_consumed_by_later_grant_clears_the_old_tail() {
    let (start, me) = minor();
    let mut s = start.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_player(me, |p| {
        p.set_tech_queue(&[TechKind::Mining, TechKind::AnimalHusbandry]);
        p.complete_tech(TechKind::Writing);
    });
    let mut sim = Simulator::from_snapshot(s);
    let mut driver = NpcDriver::new();
    driver.state.seat_mut(me).pending_research.techs = vec![
        (bid(TechKind::Writing, 10), 10),
        (bid(TechKind::AnimalHusbandry, 1), 1),
    ];
    let rng = sim.state().rng().gameplay;
    play(
        &mut sim,
        me,
        &mut driver,
        ProgressionOrder::QueueTech {
            selection: ResearchSelection::Path(vec![]),
            mode: ResearchMode::Exclusive,
        },
    );
    assert_eq!(
        driver.state.seat_mut(me).research_target,
        Some(TechKind::Writing)
    );
    play(
        &mut sim,
        me,
        &mut driver,
        ProgressionOrder::ChooseTech {
            tech: TechKind::AnimalHusbandry,
        },
    );
    assert_eq!(sim.state().rng().gameplay, rng);
}
