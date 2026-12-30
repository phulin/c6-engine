use super::*;
use crate::{MapProfile, MatchConfig, Simulator};
use c6_core::{EntityId, PlayerId, RouteTier};

#[test]
fn attack_reach_equals_full_reach_filtered_after_search() {
    let rules = c6_rules::stock_rules();
    let actor = PlayerId::new(0);
    let mut paths = PathScratch::default();
    for seed in 1..=12 {
        let mut state = Simulator::new_stock(MatchConfig {
            map_seed: seed,
            profile: MapProfile::Custom {
                width: 24,
                height: 16,
                wrap_x: seed % 2 == 0,
            },
            ..Default::default()
        })
        .snapshot();
        let id = state.players().get(actor).unwrap().units[1];
        let start = state.units().get(id).unwrap().plot;
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if seed % 3 == 0 {
            for i in 0..w.state().board().plot_count() {
                w.set_route(PlotId::from_index(i), RouteTier::Railroad);
            }
        }
        w.player_facts_mut(actor)
            .unwrap()
            .techs
            .insert(rules.embark_tech.unwrap().index());
        let nearby: Vec<_> = w
            .state()
            .board()
            .geometry()
            .in_radius(start, 6)
            .map(|(p, _)| p)
            .collect();
        w.update_player_sight(actor, |p, _, _| {
            for plot in &nearby {
                p.visible.insert(plot.index());
                p.discovered.insert(plot.index());
            }
        });
        let mut nav = Navigation::default();
        for mp in [256, 257, 512, 768, 1024] {
            w.edit_unit(id, |u| {
                u.kind = c6_core::UnitKind::Scout;
                u.movement = Mp::from_q8(mp);
                u.movement_start = Mp::from_q8(768);
            });
            let s = w.state();
            let rt = SimRuntime::rebuild(s);
            let unit = s.units().get(id).unwrap();
            let mut collect = |target| {
                assert!(run::<true>(
                    rules,
                    s,
                    &rt,
                    &mut nav,
                    &mut paths,
                    unit,
                    NavView::Observed(actor),
                    target,
                    usize::MAX,
                    None
                ));
                paths.results.clone()
            };
            let mut expected = collect(Target::Reach(1));
            expected.retain(|a| a.unit_remaining.is_some_and(|v| !v.is_zero()));
            assert_eq!(
                collect(Target::AttackReach),
                expected,
                "seed {seed}, mp {mp}"
            );
        }
    }
}

#[test]
fn testing_a_goal_agrees_with_the_full_search_while_exploring() {
    let rules = c6_rules::stock_rules();
    let actor = PlayerId::new(0);
    let (mut reached, mut refused) = (0, 0);
    for seed in 1..=12u32 {
        let mut state = Simulator::new_stock(MatchConfig {
            map_seed: seed.into(),
            profile: MapProfile::Custom {
                width: 24,
                height: 16,
                wrap_x: seed % 2 == 0,
            },
            ..Default::default()
        })
        .snapshot();
        let id = state.players().get(actor).unwrap().units[1];
        let start = state.units().get(id).unwrap().plot;
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.edit_unit(id, |u| {
            u.kind = if seed % 4 == 0 {
                c6_core::UnitKind::Galley
            } else {
                c6_core::UnitKind::Scout
            };
            u.movement = Mp::from_whole(seed % 4);
        });
        if seed % 3 == 0 {
            w.player_facts_mut(actor)
                .unwrap()
                .techs
                .insert(rules.embark_tech.unwrap().index());
        }
        let geom = w.state().board().geometry().clone();
        for i in 0..geom.plot_count() as u32 {
            // Friendly stacks can be crossed, but not stopped on.
            let p = PlotId::new(i);
            let land = w.state().board().is_passable_land(p);
            if p != start && land && i.wrapping_mul(0x9e37_79b9) >> 28 < 4 {
                crate::world::spawn_unit(&mut w, actor, c6_core::UnitKind::Warrior, p, None);
            }
        }
        // Carry the region labels across each new stretch of explored map.
        let mut nav = Navigation::default();
        let mut paths = PathScratch::default();
        for radius in [2, 5, 9] {
            let seen: Vec<_> = geom.in_radius(start, radius).map(|(p, _)| p).collect();
            w.update_player_sight(actor, |p, _, _| {
                for plot in &seen {
                    p.discovered.insert(plot.index());
                }
            });
            let s = w.state();
            let rt = SimRuntime::rebuild(s);
            let u = s.units().get(id).unwrap();
            let view = crate::movement::exploration_view(rules, s, u);
            let mut search = |nav: &mut Navigation, target| {
                run::<false>(
                    rules,
                    s,
                    &rt,
                    nav,
                    &mut paths,
                    u,
                    view,
                    target,
                    usize::MAX,
                    None,
                )
            };
            for i in 0..geom.plot_count() as u32 {
                let goal = PlotId::new(i);
                let full = search(
                    &mut Navigation::default(),
                    Target::Order {
                        goal: Some(goal),
                        policy: RoutePolicy::MOVE,
                        avoid: None,
                    },
                );
                assert_eq!(
                    search(&mut nav, Target::Test(goal)),
                    full,
                    "seed {seed}, radius {radius}, {start:?} to {goal:?}"
                );
                *if full { &mut reached } else { &mut refused } += 1;
            }
        }
    }
    assert!(reached > 1000 && refused > 1000, "{reached} {refused}");
}
