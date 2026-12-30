//! Player operations and replay on the default Trajan/Qin opening.
use c6_core::UnitKind;
use c6_core::{CivicKind, PlayerId, TechKind};
use c6_rules::{Leader, stock_rules};
use c6_sim::{
    Command, Obligation,
    ProgressionOrder::*,
    ResearchMode::{self, *},
    ResearchSelection::{self, *},
    Simulator, UnitOrder, progression,
};

use c6_view::PlayerView;

const A: PlayerId = PlayerId::new(0);
fn duel() -> Simulator {
    Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
}
fn tech(mode: ResearchMode, selection: ResearchSelection<TechKind>) -> Command {
    Command::Progression(QueueTech { selection, mode })
}
fn civic(mode: ResearchMode, selection: ResearchSelection<CivicKind>) -> Command {
    Command::Progression(QueueCivic { selection, mode })
}
fn view(s: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(s, A).unwrap()
}

#[test]
fn ordered_paths_replay_and_keep_the_original_front_only_once() {
    let mut sim = duel();
    let settler = view(&sim)
        .player()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    assert!(
        view(&sim)
            .iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseTech)
    );
    sim.execute(
        A,
        tech(
            Exclusive,
            Path(vec![
                TechKind::Pottery,
                TechKind::Writing,
                TechKind::Mining,
                TechKind::AnimalHusbandry,
                TechKind::Archery,
            ]),
        ),
    )
    .unwrap();
    sim.execute(
        A,
        civic(
            Append,
            Path(vec![
                CivicKind::CodeOfLaws,
                CivicKind::ForeignTrade,
                CivicKind::EarlyEmpire,
            ]),
        ),
    )
    .unwrap();
    assert!(
        !view(&sim)
            .iter_available_techs()
            .collect::<Vec<_>>()
            .contains(&TechKind::Writing)
    );
    assert!(
        !view(&sim)
            .iter_available_civics()
            .collect::<Vec<_>>()
            .contains(&CivicKind::EarlyEmpire)
    );
    let mut replay = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    let orders = [
        tech(Prepend, Single(TechKind::Mining)),
        tech(Append, Path(vec![TechKind::Pottery, TechKind::Irrigation])),
        civic(Append, Single(CivicKind::Craftsmanship)),
        civic(
            Prepend,
            Path(vec![CivicKind::CodeOfLaws, CivicKind::Craftsmanship]),
        ),
        civic(
            Append,
            Path(vec![
                CivicKind::StateWorkforce,
                CivicKind::PoliticalPhilosophy,
            ]),
        ),
    ];
    let decoded: Vec<Command> =
        serde_json::from_slice(&serde_json::to_vec(&orders).unwrap()).unwrap();
    for (cmd, restored) in orders.into_iter().zip(decoded) {
        let result = sim.trace_decision(A, cmd).unwrap();
        assert_eq!(replay.trace_decision(A, restored).unwrap(), result);
        assert_eq!(sim.state(), replay.state());
    }
    let v = view(&sim);
    assert!(v.tech_queue().eq([
        TechKind::Mining,
        TechKind::Pottery,
        TechKind::Writing,
        TechKind::AnimalHusbandry,
        TechKind::Archery,
        TechKind::Irrigation
    ]));
    assert!(v.player().civic_queue().eq([
        CivicKind::CodeOfLaws,
        CivicKind::Craftsmanship,
        CivicKind::ForeignTrade,
        CivicKind::EarlyEmpire,
        CivicKind::StateWorkforce,
        CivicKind::PoliticalPhilosophy
    ]));
    assert!(
        !v.iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseTech)
    );
    assert!(
        !v.iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseCivic)
    );
    for cmd in [
        tech(Exclusive, Path(vec![])),
        civic(Exclusive, Path(vec![])),
    ] {
        sim.execute(A, cmd).unwrap();
    }
    assert!(
        view(&sim)
            .iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseTech)
    );
    assert!(
        view(&sim)
            .iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseCivic)
    );
}

#[test]
fn scalar_and_path_changes_preserve_partial_progress() {
    let mut s = duel();
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(A)
        .unwrap()
        .set_current_tech(Some(TechKind::Pottery));
    progression::credit_science(&mut w, A, 137);
    progression::credit_culture(&mut w, A, 149);
    s = Simulator::from_snapshot(state);
    let mut run = |cmd| {
        s.execute(A, cmd).unwrap();
    };
    run(tech(Append, Single(TechKind::Pottery)));
    run(tech(
        Append,
        Path(vec![TechKind::Pottery, TechKind::Writing]),
    ));
    run(civic(Append, Path(vec![CivicKind::Craftsmanship])));
    run(civic(Append, Single(CivicKind::Craftsmanship)));
    run(Command::Progression(ChooseCivic {
        civic: CivicKind::CodeOfLaws,
    }));
    run(Command::Progression(ChooseTech {
        tech: TechKind::Pottery,
    }));
    run(tech(Exclusive, Path(vec![])));
    run(civic(Exclusive, Path(vec![])));
    let p = s.state().players().get(A).unwrap();
    assert_eq!((p.current_tech, p.current_civic), (None, None));
    assert_eq!(
        (
            p.tech_progress[TechKind::Pottery.index()],
            p.civic_progress[CivicKind::CodeOfLaws.index()]
        ),
        (137, 149)
    );
}

#[test]
fn invalid_reorders_and_missing_prerequisites_are_atomic() {
    let mut s = duel();
    s.execute(
        A,
        tech(Exclusive, Path(vec![TechKind::Pottery, TechKind::Writing])),
    )
    .unwrap();
    s.execute(A, civic(Append, Single(CivicKind::ForeignTrade)))
        .unwrap();
    let before = s.snapshot();
    for cmd in [
        tech(Prepend, Single(TechKind::Writing)),
        civic(Prepend, Single(CivicKind::ForeignTrade)),
        tech(Append, Path(vec![TechKind::Mining, TechKind::Archery])),
        civic(
            Append,
            Path(vec![CivicKind::EarlyEmpire, CivicKind::PoliticalPhilosophy]),
        ),
        tech(Exclusive, Single(TechKind::new(u16::MAX))),
        civic(Append, Single(CivicKind::new(u16::MAX))),
    ] {
        assert!(s.validate(A, &cmd).is_err());
        assert!(s.trace_decision(A, cmd).is_err());
        assert_eq!(s.state(), &before);
    }
}

#[test]
fn future_repeats_can_be_reselected_and_completed_successors_are_skipped() {
    let r = stock_rules();
    let t = r.techs.iter().find(|t| t.repeatable).unwrap();
    let c = r.civics.iter().find(|c| c.repeatable).unwrap();
    let mut s = duel();
    let research = tech(Exclusive, Path(vec![t.kind, t.kind]));
    let culture = civic(Exclusive, Path(vec![c.kind, c.kind]));
    assert!(s.validate(A, &research).is_err() && s.validate(A, &culture).is_err());
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let techs = w.state().technology_node(t).prereqs;
    let civics = w.state().civic_node(c).prereqs;
    let p = w.player_mut(A).unwrap();
    p.set_techs(techs);
    p.set_civics(civics);
    p.techs.insert(t.kind.index());
    p.civics.insert(c.kind.index());
    s = Simulator::from_snapshot(state);
    s.execute(A, research).unwrap();
    s.execute(A, culture).unwrap();
    assert!(view(&s).tech_queue().eq([t.kind, t.kind]));
    assert!(view(&s).player().civic_queue().eq([c.kind, c.kind]));
    let mut state = s.snapshot();
    let mut w = state.world_mut(&mut context);
    progression::credit_science(&mut w, A, view(&s).technology_cost(t.kind).unwrap());
    progression::credit_culture(&mut w, A, view(&s).civic_cost(c.kind).unwrap());
    let p = w.state().players().get(A).unwrap();
    assert_eq!((p.repeated_techs, p.repeated_civics), (1, 1));
    assert_eq!((p.current_tech, p.current_civic), (None, None));
}

#[test]
fn scalar_prepend_moves_one_duplicate_and_path_prepend_moves_all() {
    let mut s = duel();
    s.execute(
        A,
        tech(
            Exclusive,
            Path(vec![TechKind::Mining, TechKind::Pottery, TechKind::Pottery]),
        ),
    )
    .unwrap();
    s.execute(A, tech(Prepend, Single(TechKind::Pottery)))
        .unwrap();
    assert!(
        view(&s)
            .tech_queue()
            .eq([TechKind::Pottery, TechKind::Mining, TechKind::Pottery])
    );
    assert!(
        s.trace_decision(A, tech(Prepend, Single(TechKind::Pottery)))
            .unwrap()
            .is_empty()
    );
    s.execute(A, tech(Prepend, Path(vec![TechKind::Pottery])))
        .unwrap();
    assert!(
        view(&s)
            .tech_queue()
            .eq([TechKind::Pottery, TechKind::Mining])
    );
}

#[test]
fn resumed_activation_completes_each_front_once_and_keeps_successors_active() {
    let mut sim = duel();
    let settler = view(&sim)
        .player()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        tech(Exclusive, Path(vec![TechKind::Mining, TechKind::Pottery])),
    )
    .unwrap();
    sim.execute(A, civic(Append, Single(CivicKind::ForeignTrade)))
        .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = w.player_mut(A).unwrap();
    p.set_science_overflow(2500);
    p.set_culture_overflow(2000);
    let mut replay =
        Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap());
    let mut live = Simulator::from_snapshot(s);
    let mut events = Vec::new();
    for _ in 0..10 {
        let actor = live.state().active_player();
        let report = live.trace_decision(actor, Command::ForceEndTurn).unwrap();
        assert_eq!(
            report,
            replay.trace_decision(actor, Command::ForceEndTurn).unwrap()
        );
        events.extend(report);
        if live.state().active_player() == A {
            break;
        }
    }
    assert_eq!(live.state(), replay.state());
    assert_eq!(live.state().active_player(), A);
    assert!(
        live.state()
            .players()
            .get(A)
            .unwrap()
            .has_tech(TechKind::Mining)
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| **e
                == c6_sim::Observation::CivicCompleted {
                    player: A,
                    civic: CivicKind::CodeOfLaws
                })
            .count(),
        1
    );
    let v = view(&live);
    assert!(v.tech_queue().eq([TechKind::Pottery]));
    assert!(v.player().civic_queue().eq([CivicKind::ForeignTrade]));
    assert!(
        !v.iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseTech)
    );
    assert!(
        !v.iter_obligations()
            .collect::<Vec<_>>()
            .contains(&Obligation::ChooseCivic)
    );
    assert!(v.player().science_overflow > 0 && v.player().culture_overflow > 0);
}
