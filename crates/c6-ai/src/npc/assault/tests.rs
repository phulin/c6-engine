use super::*;
use c6_rules::{Leader, WorkKind};
use c6_sim::{MatchConfig, lifecycle};
use c6_state::{DeltaLog, WorldMut};
const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);

fn duel() -> Simulator {
    let sim = Simulator::new_stock_with_leaders(
        MatchConfig::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let turn = sim.state().turn();
    let mut run = crate::stock_heuristic_runner(sim);
    run.run_until(turn).unwrap();
    run.sim
}

fn edit(sim: &Simulator, f: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state = sim.snapshot();
    f(&mut state.world_mut(&mut DeltaLog::new()));
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn setup(sim: &Simulator, actor: PlayerId) -> (Simulator, CityId) {
    let ids = sim.stock_ids();
    let s = sim.state();
    let home = s.players().get(actor).unwrap().capital;
    let center = s.cities().get(home).unwrap().plot;
    let b = s.board();
    let g = b.geometry();
    let area = land_area(s, center);
    let mut available = g.neighborhood(center, 7).filter(|&p| {
        area.contains(p.index())
            && b.owner(p).is_none()
            && b.improvement(p).is_none()
            && !s.units().iter().any(|(_, u)| u.plot == p)
            && s.cities().iter().all(|(_, c)| g.distance(p, c.plot) >= 4)
    });
    let site = available.next().unwrap();
    let mut id = CityId::NONE;
    let sim = edit(sim, |w| {
        w.set_active_player(actor);
        w.set_met(actor, ROME);
        w.set_met(actor, QIN);
        let mut unit = *s
            .units()
            .iter()
            .find(|(_, u)| u.kind == ids.warrior)
            .unwrap()
            .1;
        unit.owner = ROME;
        unit.kind = ids.settler;
        unit.plot = site;
        let settler = w.spawn_unit(unit);
        id = lifecycle::apply_found_city(
            sim.rules(),
            ids,
            w,
            ROME,
            settler,
            site,
            "Frontier".into(),
        );
        unit.owner = actor;
        unit.kind = ids.warrior;
        for plot in available.take(6) {
            unit.plot = plot;
            w.spawn_unit(unit);
        }
        w.update_player_sight(actor, |vis, _, _| {
            vis.discovered.insert(site.index());
            vis.visible.remove(site.index());
        });
    });
    (sim, id)
}

fn observe(driver: &mut NpcDriver, sim: &Simulator) -> CityTargets {
    let actor = sim.state().active_player();
    let v = PlayerView::from_simulator(sim, actor).unwrap();
    driver.observe_city_targets(sim, &v);
    driver.state().seats[actor.index()].city_targets.clone()
}

#[test]
fn both_duel_minors_retain_peacetime_paths_and_rank_war_assaults_across_restore() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (sim, id) = setup(&start, actor);
        let key = Key {
            owner: ROME,
            city: id,
        };
        let mut npc = NpcDriver::new();
        let peace = observe(&mut npc, &sim);
        assert!(peace.connected(key));
        assert!(peace.proposal().is_none());
        let war = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.set_war(actor, ROME, true);
            w.change_war_score_q8(actor, ROME, 500 * 256);
        });
        let v = PlayerView::from_simulator(&war, actor).unwrap();
        assert!(!v.iter_visible_foreign_cities().any(|c| c.id == id));
        // A first lookup at war is blocked even on a fully passable road.
        let cold = observe(&mut NpcDriver::new(), &war);
        assert!(!cold.connected(key));
        assert!(cold.proposal().is_none());
        let mut rng = war.state().rng().policy;
        // Compare independent evaluator bids from the same pre-order knowledge.
        // A live tree reserves its target until it exits.
        let mut bids = npc.clone();
        let cmd = npc.choose_from_simulator(&war, &mut rng);
        let proposal = npc.state().seats[actor.index()]
            .city_targets
            .proposal()
            .unwrap();
        assert_eq!(proposal.target, id);
        assert_eq!(proposal.operation, AssaultType::Early);
        let checkpoint = crate::MatchSnapshot {
            state: war.snapshot(),
            npc_ai: npc.state().clone(),
            policy_rng: rng,
        };
        let bytes = bincode::serialize(&checkpoint).unwrap();
        let mut restored = crate::MatchRunner::from_snapshot(
            bincode::deserialize(&bytes).unwrap(),
            Vec::new(),
            true,
        );
        let mut live = war;
        for step in [&mut live, &mut restored.sim] {
            step.execute(actor, cmd.clone()).unwrap();
        }
        assert_eq!(live.state(), restored.sim.state());
        let mut other_rng = rng;
        if live.state().active_player() == actor {
            assert_eq!(
                npc.choose_from_simulator(&live, &mut rng),
                restored
                    .npc_driver
                    .choose_from_simulator(&restored.sim, &mut other_rng)
            );
            assert_eq!(npc.state(), restored.npc_driver.state());
        }
        let walls = edit(&live, |w| {
            w.set_turn(live.state().turn() + 1);
            w.set_active_player(actor);
            w.edit_city(id, |c| {
                c.outer_hp = 100;
                c.outer_max_hp = 100;
            });
        });
        let siege = observe(&mut bids, &walls).proposal().unwrap();
        assert_eq!(siege.target, id);
        assert!(matches!(
            siege.operation,
            AssaultType::Siege | AssaultType::WartimeSiege
        ));
        let lost = edit(&walls, |w| {
            w.set_turn(walls.state().turn() + 1);
            w.change_war_score_q8(actor, ROME, -5000 * 256);
        });
        assert!(observe(&mut bids, &lost).proposal().is_none());
    }
}

#[test]
fn district_reports_refresh_works_and_owner_in_fog_without_updating_player_view() {
    let actor = PlayerId::new(2);
    let (sim, id) = setup(&duel(), actor);
    let site = sim.state().cities().get(id).unwrap().plot;
    let mut npc = NpcDriver::new();
    let report = observe(&mut npc, &sim);
    assert!(
        report
            .reports
            .iter()
            .find(|r| r.key.city == id)
            .unwrap()
            .works
            .is_empty()
    );
    let turn = sim.state().turn();
    let sim = edit(&sim, |w| {
        w.set_turn(turn + 1);
        w.edit_city(id, |c| {
            c.population = 8;
            c.works.push(Work {
                authorship: None,
                relic: Some(1),
                artifact: None,
                kind: WorkKind::Relic,
                creator: c6_core::UnitId::NONE,
                slot: c6_state::works::Slot {
                    city: id,
                    venue: c6_state::works::Venue::Building(sim.stock_ids().palace),
                    index: 0,
                },
                movable_on: turn,
            });
        });
    });
    let report = observe(&mut npc, &sim);
    let city = report.reports.iter().find(|r| r.key.city == id).unwrap();
    assert_eq!(city.population, 8);
    assert_eq!(city.works.len(), 1);
    assert_eq!(
        city.output,
        economy::city_output_whole(sim.rules(), sim.state(), id)
    );
    let sim = edit(&sim, |w| {
        w.set_turn(turn + 2);
        w.transfer_city(id, QIN);
        w.edit_city(id, |c| c.works.clear());
    });
    let report = observe(&mut npc, &sim);
    let known: Vec<_> = report.reports.iter().filter(|r| r.plot == site).collect();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].key.owner, QIN);
    assert!(known[0].works.is_empty());
    assert!(
        PlayerView::from_simulator(&sim, actor)
            .unwrap()
            .visible_owning_city(site)
            .is_none()
    );
    let sim = edit(&sim, |w| {
        w.set_turn(turn + 3);
        w.remove_city(id);
    });
    assert!(
        !observe(&mut npc, &sim)
            .reports
            .iter()
            .any(|r| r.plot == site)
    );
}

#[test]
fn discovery_wonder_only_waits_for_a_district_and_center_path() {
    let actor = PlayerId::new(3);
    let (base, id) = setup(&duel(), actor);
    let c = base.state().cities().get(id).unwrap();
    let center = c.plot;
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| p != center && !base.state().board().has_structure(p))
        .unwrap();
    let kind = base.stock_ids().pyramids;
    let turn = base.state().turn();
    let sim = edit(&base, |w| {
        w.place_wonder_site(c6_state::WonderSite {
            kind,
            city: id,
            plot,
            connections: [None, None],
        });
        w.edit_city(id, |c| {
            c.works.push(Work {
                authorship: None,
                relic: Some(0),
                artifact: None,
                kind: WorkKind::Relic,
                creator: c6_core::UnitId::NONE,
                slot: c6_state::works::Slot {
                    city: id,
                    venue: c6_state::works::Venue::Building(base.stock_ids().palace),
                    index: 0,
                },
                movable_on: turn,
            })
        });
        w.update_player_sight(actor, |vis, _, _| {
            vis.visible.remove(center.index());
            vis.discovered.remove(center.index());
            vis.visible.insert(plot.index());
            vis.discovered.insert(plot.index());
        });
    });
    let mut npc = NpcDriver::new();
    let first = observe(&mut npc, &sim);
    let key = Key {
        owner: ROME,
        city: id,
    };
    let r = first.reports.iter().find(|r| r.key == key).unwrap();
    assert_eq!(r.plot, center);
    assert!(r.wonders.contains(kind.index()));
    assert!(r.defenses.is_empty() && r.works.is_empty());
    assert!(!first.connected(key));
    let sim = edit(&sim, |w| {
        w.set_turn(turn + 1);
        w.update_player_sight(actor, |vis, _, _| {
            vis.visible.remove(plot.index());
            vis.discovered.insert(center.index());
        });
    });
    let next = observe(&mut npc, &sim);
    let r = next.reports.iter().find(|r| r.key == key).unwrap();
    assert!(r.wonders.contains(kind.index()));
    assert_eq!(r.defenses.len(), 1);
    assert_eq!(r.works.len(), 1);
    assert!(next.connected(key));
    let sim = edit(&sim, |w| {
        w.set_turn(turn + 2);
        w.set_war(actor, ROME, true);
        w.change_war_score_q8(actor, ROME, 1000 * 256);
    });
    let mut without = npc.clone();
    let with = observe(&mut npc, &sim).proposal().unwrap();
    let empty = edit(&sim, |w| w.edit_city(id, |c| c.works.clear()));
    let no = observe(&mut without, &empty).proposal().unwrap();
    assert_eq!(
        with.value_q8 - no.value_q8,
        crate::npc::value::income(12 * 256, 512, 100)
    );
}

#[test]
fn discovery_transfer_then_reacquisition_does_not_restore_old_peacetime_path() {
    let actor = PlayerId::new(2);
    let (base, id) = setup(&duel(), actor);
    let turn = base.state().turn();
    let mut npc = NpcDriver::new();
    let key = Key {
        owner: ROME,
        city: id,
    };
    assert!(observe(&mut npc, &base).connected(key));
    let next = edit(&base, |w| {
        w.set_turn(turn + 1);
        w.transfer_city(id, QIN);
    });
    let report = observe(&mut npc, &next);
    assert!(!report.connected(key));
    assert!(report.connected(Key {
        owner: QIN,
        city: id
    }));
    let retaken = edit(&next, |w| {
        w.set_turn(turn + 2);
        w.set_war(actor, ROME, true);
        w.transfer_city(id, ROME);
    });
    let last = observe(&mut npc, &retaken);
    assert!(!last.connected(key));
    assert!(last.proposal().is_none());
}

mod operations;
