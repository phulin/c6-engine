//! Player operations and replay on the default Trajan/Qin opening.
use c6_core::{CivicKind, PlayerId, TechKind};
use c6_rules::{Leader, stock_rules};
use c6_sim::{
    Command,
    GameEvent::*,
    Obligation,
    ProgressionOrder::*,
    ResearchMode::{self, *},
    ResearchSelection::{self, *},
    Simulator, UnitOrder, progression,
};

use c6_view::PlayerView;

const A: PlayerId = PlayerId::new(0);
fn duel() -> Simulator {
    Simulator::new_stock_with_leaders(Default::default(), &[Leader::Trajan, Leader::QinShiHuang])
        .with_runtime_verification(true)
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
    let i = sim.stock_ids();
    let settler = view(&sim)
        .player()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == i.settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    assert!(view(&sim).obligations().contains(&Obligation::ChooseTech));
    sim.execute(
        A,
        tech(
            Exclusive,
            Path(vec![
                i.pottery,
                i.writing,
                i.mining,
                i.animal_husbandry,
                i.archery,
            ]),
        ),
    )
    .unwrap();
    sim.execute(
        A,
        civic(
            Append,
            Path(vec![i.c_code_of_laws, i.c_foreign_trade, i.c_early_empire]),
        ),
    )
    .unwrap();
    assert!(!view(&sim).available_techs().contains(&i.writing));
    assert!(!view(&sim).available_civics().contains(&i.c_early_empire));
    let mut replay = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let orders = [
        tech(Prepend, Single(i.mining)),
        tech(Append, Path(vec![i.pottery, i.irrigation])),
        civic(Append, Single(i.c_craftsmanship)),
        civic(Prepend, Path(vec![i.c_code_of_laws, i.c_craftsmanship])),
        civic(
            Append,
            Path(vec![i.c_state_workforce, i.c_political_philosophy]),
        ),
    ];
    let decoded: Vec<Command> =
        serde_json::from_slice(&serde_json::to_vec(&orders).unwrap()).unwrap();
    for (cmd, restored) in orders.into_iter().zip(decoded) {
        let result = sim.execute(A, cmd).unwrap();
        assert_eq!(replay.execute(A, restored).unwrap(), result);
        assert_eq!(sim.state(), replay.state());
    }
    let v = view(&sim);
    assert!(v.tech_queue().eq([
        i.mining,
        i.pottery,
        i.writing,
        i.animal_husbandry,
        i.archery,
        i.irrigation
    ]));
    assert!(v.civic_queue().eq([
        i.c_code_of_laws,
        i.c_craftsmanship,
        i.c_foreign_trade,
        i.c_early_empire,
        i.c_state_workforce,
        i.c_political_philosophy
    ]));
    assert!(!v.obligations().contains(&Obligation::ChooseTech));
    assert!(!v.obligations().contains(&Obligation::ChooseCivic));
    for cmd in [
        tech(Exclusive, Path(vec![])),
        civic(Exclusive, Path(vec![])),
    ] {
        sim.execute(A, cmd).unwrap();
    }
    assert!(view(&sim).obligations().contains(&Obligation::ChooseTech));
    assert!(view(&sim).obligations().contains(&Obligation::ChooseCivic));
}

#[test]
fn scalar_and_path_notifications_and_partial_progress() {
    let mut s = duel();
    let (r, i) = stock_rules();
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(A).unwrap().set_current_tech(Some(i.pottery));
    progression::credit_science(r, &mut w, A, 137);
    progression::credit_culture(r, &mut w, A, 149);
    s = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut run = |cmd| s.execute(A, cmd).unwrap().events;
    assert!(run(tech(Append, Single(i.pottery))).is_empty());
    assert_eq!(
        run(tech(Append, Path(vec![i.pottery, i.writing]))),
        [TechQueueChanged { player: A }]
    );
    assert_eq!(
        run(civic(Append, Path(vec![i.c_craftsmanship]))),
        [
            CivicSelected {
                player: A,
                civic: Some(i.c_code_of_laws)
            },
            CivicQueueChanged { player: A }
        ]
    );
    assert!(run(civic(Append, Single(i.c_craftsmanship))).is_empty());
    assert_eq!(
        run(Command::Progression(ChooseCivic {
            civic: i.c_code_of_laws
        })),
        [CivicQueueChanged { player: A }]
    );
    assert_eq!(
        run(Command::Progression(ChooseTech { tech: i.pottery })),
        [TechQueueChanged { player: A }]
    );
    assert_eq!(
        run(tech(Exclusive, Path(vec![]))),
        [
            TechSelected {
                player: A,
                tech: None
            },
            TechQueueChanged { player: A }
        ]
    );
    assert_eq!(
        run(civic(Exclusive, Path(vec![]))),
        [
            CivicSelected {
                player: A,
                civic: None
            },
            CivicQueueChanged { player: A }
        ]
    );
    let p = s.state().players().get(A).unwrap();
    assert_eq!(
        (
            p.tech_progress[i.pottery.index()],
            p.civic_progress[i.c_code_of_laws.index()]
        ),
        (137, 149)
    );
}

#[test]
fn invalid_reorders_and_missing_prerequisites_are_atomic() {
    let mut s = duel();
    let i = s.stock_ids();
    s.execute(A, tech(Exclusive, Path(vec![i.pottery, i.writing])))
        .unwrap();
    s.execute(A, civic(Append, Single(i.c_foreign_trade)))
        .unwrap();
    let before = s.snapshot();
    for cmd in [
        tech(Prepend, Single(i.writing)),
        civic(Prepend, Single(i.c_foreign_trade)),
        tech(Append, Path(vec![i.mining, i.archery])),
        civic(
            Append,
            Path(vec![i.c_early_empire, i.c_political_philosophy]),
        ),
        tech(Exclusive, Single(TechKind::new(u16::MAX))),
        civic(Append, Single(CivicKind::new(u16::MAX))),
    ] {
        assert!(s.validate(A, &cmd).is_err());
        assert!(s.execute(A, cmd).is_err());
        assert_eq!(s.state(), &before);
    }
}

#[test]
fn future_repeats_can_be_reselected_and_completed_successors_are_skipped() {
    let (r, _) = stock_rules();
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
    let mut p = w.player_mut(A).unwrap();
    p.set_techs(techs);
    p.set_civics(civics);
    p.insert_tech(t.kind);
    p.insert_civic(c.kind);
    s = Simulator::from_snapshot(state);
    s.execute(A, research).unwrap();
    s.execute(A, culture).unwrap();
    assert!(view(&s).tech_queue().eq([t.kind, t.kind]));
    assert!(view(&s).civic_queue().eq([c.kind, c.kind]));
    let mut state = s.snapshot();
    let mut w = state.world_mut(&mut context);
    progression::credit_science(r, &mut w, A, view(&s).technology_cost(t.kind).unwrap());
    progression::credit_culture(r, &mut w, A, view(&s).civic_cost(c.kind).unwrap());
    let p = w.state().players().get(A).unwrap();
    assert_eq!((p.repeated_techs, p.repeated_civics), (1, 1));
    assert_eq!((p.current_tech, p.current_civic), (None, None));
}

#[test]
fn scalar_prepend_moves_one_duplicate_and_path_prepend_moves_all() {
    let mut s = duel();
    let i = s.stock_ids();
    s.execute(
        A,
        tech(Exclusive, Path(vec![i.mining, i.pottery, i.pottery])),
    )
    .unwrap();
    s.execute(A, tech(Prepend, Single(i.pottery))).unwrap();
    assert!(view(&s).tech_queue().eq([i.pottery, i.mining, i.pottery]));
    assert!(
        s.execute(A, tech(Prepend, Single(i.pottery)))
            .unwrap()
            .events
            .is_empty()
    );
    s.execute(A, tech(Prepend, Path(vec![i.pottery]))).unwrap();
    assert!(view(&s).tech_queue().eq([i.pottery, i.mining]));
}

#[test]
fn resumed_activation_completes_each_front_once_and_keeps_successors_active() {
    let mut sim = duel();
    let i = sim.stock_ids();
    let settler = view(&sim)
        .player()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == i.settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    sim.execute(A, tech(Exclusive, Path(vec![i.mining, i.pottery])))
        .unwrap();
    sim.execute(A, civic(Append, Single(i.c_foreign_trade)))
        .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(A).unwrap();
    p.set_science_overflow(2500);
    p.set_culture_overflow(2000);
    let mut replay =
        Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap())
            .with_runtime_verification(true);
    let mut live = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut events = Vec::new();
    for _ in 0..10 {
        let actor = live.state().active_player();
        let report = live.execute(actor, Command::ForceEndTurn).unwrap();
        assert_eq!(
            report,
            replay.execute(actor, Command::ForceEndTurn).unwrap()
        );
        events.extend(report.events);
        if live.state().active_player() == A {
            break;
        }
    }
    assert_eq!(live.state(), replay.state());
    assert_eq!(live.state().active_player(), A);
    assert_eq!(
        events
            .iter()
            .filter(|e| **e
                == TechCompleted {
                    player: A,
                    tech: i.mining
                })
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| **e
                == CivicCompleted {
                    player: A,
                    civic: i.c_code_of_laws
                })
            .count(),
        1
    );
    let v = view(&live);
    assert!(v.tech_queue().eq([i.pottery]));
    assert!(v.civic_queue().eq([i.c_foreign_trade]));
    assert!(!v.obligations().contains(&Obligation::ChooseTech));
    assert!(!v.obligations().contains(&Obligation::ChooseCivic));
    assert!(v.player().science_overflow > 0 && v.player().culture_overflow > 0);
}
