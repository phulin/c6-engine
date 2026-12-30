//! Seeded shared trees, discovery and repeated completion effects.
use super::*;
use c6_core::TechKind;
use c6_rules::{Channel, Era, TargetKind};
use c6_sim::ProgressionOrder;
use c6_sim::state::research::Node;
use c6_sim::{modifiers::Evaluation, progression};

fn layout(seed: u64) -> GameState {
    let r = stock_rules();
    let mut s = GameState::new(
        seed,
        7,
        150,
        Board::new(8, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    progression::research::initialize(&mut s.world_with_rules(r, &mut c6_sim::SimRuntime::setup()));
    s
}

fn check(nodes: &[Node], all: &[Node]) {
    for n in nodes {
        let prev = all
            .iter()
            .map(|d| d.cost)
            .filter(|&c| c < n.cost)
            .max()
            .unwrap();
        let choices = all.iter().filter(|d| d.cost == prev).count();
        let slots = all.iter().filter(|d| d.cost == n.cost).count();
        assert!(!n.prereqs.is_empty());
        assert!(n.prereqs.count() as usize <= choices.div_ceil(slots));
        for idx in n.prereqs.iter_ones() {
            assert_eq!(all[idx].cost, prev);
        }
    }
}

#[test]
fn both_trees_roll_in_columns_allow_empty_costs_and_persist_once() {
    let r = stock_rules();
    let mut empty = false;
    let mut different = false;
    for seed in 0..128 {
        let mut s = layout(seed);
        let tree = s.research().unwrap();
        assert_eq!((tree.techs.len(), tree.civics.len()), (8, 6));
        assert_eq!(tree, layout(seed).research().unwrap());
        different |= tree != layout(0).research().unwrap();
        empty |=
            tree.techs.iter().all(|n| n.cost != 2300) || tree.civics.iter().all(|n| n.cost != 3300);
        check(
            &tree.techs,
            &r.techs
                .iter()
                .map(|d| s.technology_node(d))
                .collect::<Vec<_>>(),
        );
        check(
            &tree.civics,
            &r.civics.iter().map(|d| s.civic_node(d)).collect::<Vec<_>>(),
        );
        for n in &tree.techs {
            let d = &r.techs[n.index as usize];
            assert!(d.random_costs.is_some_and(|pair| pair.contains(&n.cost)) || n.cost == d.cost);
        }
        let before = s.clone();
        progression::research::initialize(
            &mut s.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        );
        assert_eq!(s, before);
    }
    assert!(different && empty);
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
    });
    let state: GameState =
        serde_json::from_value(serde_json::to_value(sim.state()).unwrap()).unwrap();
    let restored = Simulator::from_snapshot(state);
    assert_eq!(restored.state().research(), sim.state().research());
    assert_eq!(restored.state().rng(), sim.state().rng());
}

#[test]
fn a_single_known_prerequisite_reveals_the_node_but_selection_needs_all() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
    });
    let mut s = sim.snapshot();
    let (tree, node) = (0..100)
        .find_map(|seed| {
            let tree = layout(seed).research()?.clone();
            let node = *tree.techs.iter().find(|n| n.prereqs.count() > 1)?;
            Some((tree, node))
        })
        .unwrap();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_research(tree);
    let tech = r.techs[node.index as usize].kind;
    let cmd = Command::Progression(ProgressionOrder::ChooseTech { tech });
    let mut sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.technology_node(tech).is_none());
    assert!(view.technology_cost(tech).is_none());
    assert!(sim.validate(A, &cmd).is_err());
    for (i, idx) in node.prereqs.iter_ones().enumerate() {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::new(idx as u16).index());
        sim = Simulator::from_snapshot(state);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.technology_node(tech), Some(node));
        assert_eq!(view.technology_cost(tech), Some(node.cost * 120));
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .technology_node(tech)
                .is_none()
        );
        let eligible = i + 1 == node.prereqs.count() as usize;
        assert_eq!(
            view.iter_available_techs()
                .collect::<Vec<_>>()
                .contains(&tech),
            eligible
        );
        assert_eq!(sim.validate(A, &cmd).is_ok(), eligible);
    }
    sim.execute(A, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(
        progression::credit_science(&mut w, A, node.cost * 120 - 1),
        None
    );
    assert_eq!(progression::credit_science(&mut w, A, 1), Some(tech));
}

#[test]
fn boosted_hidden_tech_uses_the_rolled_cost_without_unlocking_its_prerequisites() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
    });
    let mut s = sim.snapshot();
    let (tree, node) = (0..100)
        .find_map(|seed| {
            let tree = layout(seed).research()?.clone();
            let node = *tree.techs.iter().find(|n| n.cost == 2300)?;
            Some((tree, node))
        })
        .unwrap();
    let tech = r.techs[node.index as usize].kind;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_research(tree);
    assert!(progression::boost_tech(&mut w, A, tech));
    let sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.technology_cost(tech), Some(276000));
    assert_eq!(view.player().tech_progress[tech.index()], 109900);
    assert!(
        !view
            .iter_available_techs()
            .collect::<Vec<_>>()
            .contains(&tech)
    );
}

#[test]
fn civic_unlock_requires_all_generated_edges_and_cost_changes_with_world_era() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
    });
    let mut s = sim.snapshot();
    let (tree, node) = (0..100)
        .find_map(|seed| {
            let tree = layout(seed).research()?.clone();
            let node = *tree.civics.iter().find(|n| n.cost == 3300)?;
            Some((tree, node))
        })
        .unwrap();
    let civic = r.civics[node.index as usize].kind;
    let cmd = Command::Progression(ProgressionOrder::ChooseCivic { civic });
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_research(tree);
    let mut sim = Simulator::from_snapshot(s);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .civic_node(civic)
            .is_none()
    );
    assert!(sim.validate(A, &cmd).is_err());
    for (i, idx) in node.prereqs.iter_ones().enumerate() {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_world_era(Era::Future);
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::new(idx as u16).index());
        sim = Simulator::from_snapshot(state);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.civic_node(civic), Some(node));
        assert_eq!(view.civic_cost(civic), Some(330000));
        let eligible = i + 1 == node.prereqs.count() as usize;
        assert_eq!(
            view.iter_available_civics()
                .collect::<Vec<_>>()
                .contains(&civic),
            eligible
        );
        assert_eq!(sim.validate(A, &cmd).is_ok(), eligible);
    }
    sim.execute(A, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(progression::credit_culture(&mut w, A, 329999), None);
    assert_eq!(progression::credit_culture(&mut w, A, 1), Some(civic));
}

#[test]
fn repeatables_reset_progress_and_accumulate_grants_and_project_production() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, B, 15);
        found(w, A, 2)
    });
    let tech = r.techs.iter().find(|t| t.repeatable).unwrap();
    let civic = r.civics.iter().find(|c| c.repeatable).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let prereqs = (
        w.state().technology_node(tech).prereqs,
        w.state().civic_node(civic).prereqs,
    );
    w.set_world_era(Era::Future);
    let p = w.player_mut(A).unwrap();
    p.set_techs(prereqs.0);
    p.set_civics(prereqs.1);
    let (favor, titles) = (p.diplomatic_favor, p.governor_titles);
    for n in 1..=3 {
        assert!(progression::can_research_tech(r, w.state(), A, tech.kind));
        assert!(progression::can_research_civic(r, w.state(), A, civic.kind));
        w.player_mut(A).unwrap().set_current_tech(Some(tech.kind));
        w.player_mut(A).unwrap().set_current_civic(Some(civic.kind));
        assert_eq!(
            progression::credit_science(&mut w, A, 260007),
            Some(tech.kind)
        );
        assert_eq!(
            progression::credit_culture(&mut w, A, 350011),
            Some(civic.kind)
        );
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.diplomatic_favor, favor + 50 * n);
        assert_eq!(p.governor_titles, titles + n as u8);
        assert_eq!(p.tech_progress[tech.kind.index()], 0);
        assert_eq!(p.civic_progress[civic.kind.index()], 0);
        assert_eq!((p.science_overflow, p.culture_overflow), (7 * n, 11 * n));
        assert_eq!(p.repeated_techs, n as u32 - 1);
        assert_eq!(p.repeated_civics, n as u32 - 1);
        let ctx = Evaluation::for_city(r, w.state(), A, city);
        assert_eq!(
            ctx.sum_i32(TargetKind::City, Channel::ProjectProductionPercent),
            5 * n
        );
    }
    let restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(restored, s);
}

#[test]
fn seasteads_and_mitigation_award_diplomatic_victory_points() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let t = r.techs.iter().find(|t| t.key == "seasteads").unwrap();
    let civic = r
        .civics
        .iter()
        .find(|c| c.key == "global_warming_mitigation")
        .unwrap()
        .kind;
    let initial = w.state().players().get(A).unwrap().envoys_available;
    w.player_mut(A).unwrap().set_current_tech(Some(t.kind));
    w.player_mut(A).unwrap().set_current_civic(Some(civic));
    assert_eq!(progression::credit_science(&mut w, A, 300000), Some(t.kind));
    assert_eq!(progression::credit_culture(&mut w, A, 400000), Some(civic));
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.diplomatic_victory_points, 2);
    assert_eq!(p.envoys_available, initial + 3);
}

#[test]
fn buttress_replaces_the_two_direct_shipbuilding_edges() {
    let r = stock_rules();
    let tech = |key: &str| r.techs.iter().find(|t| t.key == key).unwrap().kind;
    let buttress = tech("buttress");
    assert!(
        r.tech(buttress)
            .prereqs
            .contains(TechKind::Shipbuilding.index())
    );
    for (key, count) in [("cartography", 1), ("mass_production", 3)] {
        let target = tech(key);
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 15);
            // Isolate the direct edges from the ordinary transitive path.
            // The other player has Shipbuilding in place of Buttress.
            for kind in [tech("education"), tech("military_tactics")] {
                for actor in [A, B] {
                    w.player_facts_mut(actor)
                        .unwrap()
                        .techs
                        .insert(kind.index());
                }
            }
            w.player_facts_mut(A)
                .unwrap()
                .techs
                .insert(buttress.index());
            w.player_facts_mut(B)
                .unwrap()
                .techs
                .insert(TechKind::Shipbuilding.index());
        });
        for actor in [A, B] {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            let edges = view.technology_node(target).unwrap().prereqs;
            assert_eq!(edges.count(), count);
            assert!(edges.contains(buttress.index()));
            assert!(!edges.contains(TechKind::Shipbuilding.index()));
            assert_eq!(
                view.iter_available_techs()
                    .collect::<Vec<_>>()
                    .contains(&target),
                actor == A
            );
        }
        assert!(
            sim.validate(
                A,
                &Command::Progression(ProgressionOrder::ChooseTech { tech: target })
            )
            .is_ok()
        );
    }
}

#[test]
fn future_civic_replaces_both_information_era_defaults_across_restore() {
    let r = stock_rules();
    let future = r.civics.iter().find(|d| d.repeatable).unwrap();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        for key in ["globalization", "social_media"] {
            let civic = r.civics.iter().find(|d| d.key == key).unwrap().kind;
            w.player_facts_mut(A).unwrap().civics.insert(civic.index());
        }
    });
    let mut state = sim.snapshot();
    let (tree, node) = (0..128)
        .find_map(|seed| {
            let tree = layout(seed).research()?.clone();
            let node = *tree
                .civics
                .iter()
                .find(|n| n.index as usize == future.kind.index() && n.prereqs.count() > 1)?;
            Some((tree, node))
        })
        .unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_research(tree);
    let sim = Simulator::from_snapshot(state);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .civic_node(future.kind)
            .is_none()
    );
    let mut state = sim.snapshot();
    for (position, index) in node.prereqs.iter_ones().enumerate() {
        let parent = &r.civics[index];
        assert_eq!(parent.era, Era::Future);
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .player_facts_mut(B)
            .unwrap()
            .civics
            .insert(parent.kind.index());
        let restored = Simulator::from_snapshot(
            bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
        );
        let view = PlayerView::from_simulator(&restored, B).unwrap();
        assert_eq!(view.civic_node(future.kind), Some(node));
        assert_eq!(
            view.iter_available_civics()
                .collect::<Vec<_>>()
                .contains(&future.kind),
            position + 1 == node.prereqs.count() as usize
        );
    }
}
