use super::*;
use c6_sim::{CityOrder, GameEvent, ProgressionOrder, UnitOrder, progression};
use c6_state::{
    delta::ResearchCompletion,
    income::CENT,
    quests::{Assignment, Quest},
};

const A: PlayerId = PlayerId::new(2);
const B: PlayerId = PlayerId::new(3);

fn copied(
    start: &Simulator,
    actor: PlayerId,
    reverse: bool,
) -> (Simulator, NpcDriver, Vec<UnitId>) {
    let (mut npc, war, _) = war(start, actor);
    let ids = start.stock_ids();
    let s = war.state();
    let p = s.players().get(actor).unwrap();
    let city = s.cities().get(p.capital).unwrap();
    let other = city
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != city.plot
                && s.board().is_passable_land(plot)
                && !s.units().iter().any(|(_, u)| u.plot == plot)
        })
        .unwrap();
    let mut slingers = vec![];
    let sim = edit(&war, |w| {
        w.set_active_player(QIN);
        if reverse {
            for (id, other) in [(A, B), (B, A)] {
                w.player_mut(id)
                    .unwrap()
                    .set_city_state(s.players().get(other).unwrap().city_state);
            }
        }
        let mut owner = w.player_mut(actor).unwrap();
        owner.set_gold(100_000);
        owner.insert_tech(ids.animal_husbandry);
        owner.insert_civic(ids.c_code_of_laws);
        owner.set_tech_queue(&[ids.archery, ids.mining, ids.pottery]);
        owner.set_civic_queue(&[ids.c_craftsmanship, ids.c_foreign_trade]);
        owner.set_science_overflow(100);
        owner.set_culture_overflow(100);
        drop(owner);
        w.edit_city(p.capital, |c| c.queue.clear());
        for (id, u) in s.units().iter().filter(|(_, u)| u.owner == actor) {
            if u.plot == city.plot {
                w.remove_unit(id);
            }
        }
        for plot in [city.plot, other] {
            let mut u = *s.units().get(p.units[0]).unwrap();
            u.kind = ids.slinger;
            u.plot = plot;
            u.hp = 100;
            u.movement = MovementPoints::from_whole(2);
            slingers.push(w.spawn_unit(u));
        }
        w.edit_quests(|log| {
            log.cancel_for(QIN);
            for (minor, objective) in [
                (A, Quest::Eureka(ids.archery)),
                (B, Quest::Inspiration(ids.c_craftsmanship)),
            ] {
                log.assign(Assignment {
                    actor: QIN,
                    minor,
                    objective,
                });
            }
        });
        let mut q = w.player_mut(QIN).unwrap();
        q.insert_tech(ids.animal_husbandry);
        q.insert_civic(ids.c_code_of_laws);
        q.set_current_tech(Some(ids.archery));
        q.set_current_civic(Some(ids.c_craftsmanship));
        drop(q);
        assert_eq!(
            progression::credit_science(war.rules(), w, QIN, 100_000),
            Some(ids.archery)
        );
        assert_eq!(w.state().quest(QIN, A), None);
        assert!(w.state().quest(QIN, B).is_some());
        assert_eq!(
            progression::credit_culture(war.rules(), w, QIN, 100_000),
            Some(ids.c_craftsmanship)
        );
        assert_eq!(w.state().quest(QIN, B), None);
        for minor in [A, B] {
            assert_eq!(
                w.state().effective_envoys(QIN, minor),
                s.effective_envoys(QIN, minor)
            );
            let m = w.state().players().get(minor).unwrap();
            assert!(m.research_reports.is_empty());
            assert_eq!(
                m.tech_progress_precise(ids.archery.index()),
                i64::from(war.rules().tech(ids.archery).cost - 1) * 100 * CENT
            );
            assert_eq!(
                m.civic_progress_precise(ids.c_craftsmanship.index()),
                i64::from(war.rules().civic(ids.c_craftsmanship).cost - 1) * 100 * CENT
            );
        }
        let mut rt = c6_sim::SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(war.rules(), w, &mut rt);
    });
    let v = PlayerView::from_simulator(&sim, actor).unwrap();
    npc.state.seat_mut(actor).observe_refits(&v);
    assert!(npc.state.seat_mut(actor).controllers.refits.is_empty());
    (sim, npc, slingers)
}

#[test]
fn copied_progress_finishes_at_activation_then_requeues_and_refits_before_recruitment() {
    let start = duel();
    let ids = start.stock_ids();
    for (actor, reverse) in [(A, false), (B, false), (A, true), (B, true)] {
        let (mut sim, mut npc, slingers) = copied(&start, actor, reverse);
        let previous = if actor == A { QIN } else { A };
        if previous == A {
            sim.execute(QIN, Command::ForceEndTurn).unwrap();
        }
        let events = sim.execute(previous, Command::ForceEndTurn).unwrap().events;
        let reports: Vec<_> = events.into_iter().filter(|e| matches!(e,
            GameEvent::TechCompleted {player,..} | GameEvent::CivicCompleted {player,..} if *player==actor)).collect();
        assert_eq!(
            reports,
            [
                GameEvent::TechCompleted {
                    player: actor,
                    tech: ids.archery
                },
                GameEvent::CivicCompleted {
                    player: actor,
                    civic: ids.c_craftsmanship
                }
            ]
        );
        let p = sim.state().players().get(actor).unwrap();
        assert_eq!(p.current_tech, Some(ids.mining));
        assert_eq!(p.current_civic, Some(ids.c_foreign_trade));
        let mut rng = sim.state().rng().policy;
        let first = npc.choose_from_simulator(&sim, &mut rng);
        assert!(matches!(
            first,
            Command::Progression(ProgressionOrder::ChooseTech { .. })
        ));
        let slots = npc.state.seat_mut(actor).controllers.refits.clone();
        assert_eq!(slots.len(), 2);
        sim.execute(actor, first).unwrap();
        assert_eq!(
            sim.state()
                .players()
                .get(actor)
                .unwrap()
                .tech_queue()
                .count(),
            1
        );
        let checkpoint = crate::MatchSnapshot {
            state: sim.snapshot(),
            npc_ai: npc.state().clone(),
            policy_rng: rng,
        };
        let mut replay = crate::MatchRunner::from_snapshot(
            bincode::deserialize(&bincode::serialize(&checkpoint).unwrap()).unwrap(),
            Vec::new(),
            true,
        );
        let mut seed = rng;
        let mut log = vec![];
        let mut upgrades = vec![];
        loop {
            let cmd = npc.choose_from_simulator(&sim, &mut rng);
            assert_eq!(
                cmd,
                replay
                    .npc_driver
                    .choose_from_simulator(&replay.sim, &mut seed)
            );
            assert_eq!(npc.state(), replay.npc_driver.state());
            assert_eq!(rng, seed);
            if let Command::Unit(UnitOrder::UpgradeUnit { unit }) = cmd {
                assert!(
                    log.iter()
                        .any(|c| matches!(c, Command::City(CityOrder::SetProduction { .. }))),
                    "{log:?}"
                );
                let assault = force(&npc, actor).unwrap();
                assert!(slots.iter().all(|&s| s < assault.slot));
                assert!(assault.units.is_empty());
                upgrades.push(unit);
            }
            let live = sim.execute(actor, cmd.clone()).unwrap();
            assert_eq!(
                live.events,
                replay.sim.execute(actor, cmd.clone()).unwrap().events
            );
            assert_eq!(sim.state(), replay.sim.state());
            if log.is_empty() {
                assert!(matches!(
                    cmd,
                    Command::Progression(ProgressionOrder::QueueCivic { .. })
                ));
                let queue: Vec<_> = sim
                    .state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .civic_queue()
                    .collect();
                assert_eq!(queue.len(), 2);
                assert_eq!(queue[0], ids.c_foreign_trade);
            }
            if cmd == Command::EndTurn {
                break;
            }
            log.push(cmd);
            assert!(log.len() < 100);
        }
        assert_eq!(upgrades, slingers, "{log:?}");
        assert!(
            sim.state()
                .players()
                .get(actor)
                .unwrap()
                .research_reports
                .is_empty()
        );
    }
}

#[test]
fn boosted_off_queue_civic_precedes_tech_even_with_both_fronts_intact() {
    let start = duel();
    let i = start.stock_ids();
    for actor in [A, B] {
        let (sim, mut npc, _) = copied(&start, actor, false);
        let mut sim = edit(&sim, |w| {
            w.set_active_player(actor);
            let mut p = w.player_mut(actor).unwrap();
            p.set_tech_queue(&[i.mining, i.pottery]);
            p.set_current_civic(Some(i.c_foreign_trade));
            drop(p);
            assert!(progression::boost_civic(
                sim.rules(),
                w,
                actor,
                i.c_craftsmanship
            ));
            assert!(progression::boost_tech(sim.rules(), w, actor, i.archery));
        });
        let p = sim.state().players().get(actor).unwrap();
        assert_eq!(
            p.research_reports
                .iter()
                .map(|r| r.completion)
                .collect::<Vec<_>>(),
            [
                ResearchCompletion::Civic {
                    player: actor,
                    civic: i.c_craftsmanship
                },
                ResearchCompletion::Technology {
                    player: actor,
                    tech: i.archery
                }
            ]
        );
        let mut rng = sim.state().rng().policy;
        let cmd = npc.choose_from_simulator(&sim, &mut rng);
        assert!(matches!(
            cmd,
            Command::Progression(ProgressionOrder::QueueCivic { .. })
        ));
        sim.execute(actor, cmd).unwrap();
        let cmd = npc.choose_from_simulator(&sim, &mut rng);
        assert!(matches!(
            cmd,
            Command::Progression(ProgressionOrder::ChooseTech { .. })
        ));
        sim.execute(actor, cmd).unwrap();
        assert_eq!(npc.state.seat_mut(actor).controllers.refits.len(), 2);
    }
}
