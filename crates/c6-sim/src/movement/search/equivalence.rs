use super::*;
use crate::{MapProfile, MatchConfig, Simulator};
use c6_core::UnitKind;
use c6_core::{EntityId, PlayerId, RouteTier};

/// The specialized loop must emit identical parent chains, ties and stopping
/// balances, even for labels that never appear in the returned path.
#[test]
fn solo_and_group_loops_agree_on_every_label() {
    let r = c6_rules::stock_rules();
    let actor = PlayerId::new(0);
    for seed in 1..=12 {
        let mut state = Simulator::new_stock(MatchConfig {
            profile: MapProfile::Custom {
                width: 24,
                height: 16,
                wrap_x: seed % 2 == 0,
            },
            game: crate::GameSettings {
                map_seed: seed,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
        .snapshot();
        let id = state.players().get(actor).unwrap().units[1];
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.grant_tech(actor, r.embark_tech.unwrap());
        if seed % 3 == 0 {
            for i in 0..w.state().board().plot_count() {
                w.set_route(PlotId::from_index(i), RouteTier::Railroad);
            }
        }
        w.replace_unit_kind(
            id,
            if seed % 4 == 0 {
                UnitKind::Horseman
            } else {
                UnitKind::Scout
            },
        );
        state.include_movement_class(id);
        let u = state.units().get(id).unwrap();
        let profile = UnitMoveProfile::new(&state, u).unwrap();
        let mut nav = Navigation::default();
        let (nav, regions) = nav.open(&state, actor, NavView::Actual).unwrap();
        let mut exploration = Navigation::default();
        let (fog, _) = exploration
            .open(&state, actor, crate::movement::exploration_view(&state, u))
            .unwrap();
        // A fully revealed projection also needs a fully revealed layer.
        let mut revealed_state = state.clone();
        let mut reveal = revealed_state.world_mut(&mut context);
        for i in 0..state.board().plot_count() {
            reveal.set_plot_discovered(actor, PlotId::from_index(i), true);
        }
        let mut complete = Navigation::default();
        let complete = complete
            .prepare(&revealed_state, actor, NavView::Actual)
            .unwrap();
        let geom = state.board().geometry();
        let (from, to) = (0..geom.plot_count())
            .map(PlotId::from_index)
            .filter(|&p| !fog.explored(p))
            .find_map(|p| {
                geom.neighbors_raw(p)
                    .into_iter()
                    .find(|&n| {
                        n.is_some()
                            && !fog.explored(n)
                            && fog.occupants(n) == Default::default()
                            && !fog.in_control_zone(&profile, n, profile.lead.started_embarked)
                    })
                    .map(|n| (p, n))
            })
            .expect("an uncontrolled edge in unexplored terrain");
        for (bound, goal) in [
            (Some(1), None),
            (Some(4), None),
            (None, Some(PlotId::new(211))),
        ] {
            for mp in [0, 29, 512, 768, 70_000] {
                let remaining = Mp::from_q8(mp);
                let q = Query {
                    costs: None,
                    hazard_sight: None,
                    avoid_hostile: false,
                    avoid: None,
                    projection: None,
                    nav,
                    geom,
                    commanders: vec![],
                    emergencies: vec![],
                    profile,
                    landing: None,
                    goal,
                    bound,
                    field: None,
                    max_mp: profile.maximum().q8(),
                    min_edge: regions.minimum(&nav, &profile, u.plot).min(mp),
                    fresh: mp == profile.maximum().q8(),
                    pack_tie: mp <= u16::MAX as u32,
                    attack_reach: false,
                    military_influence: None,
                    ranged_influence: false,
                    landing_start: false,
                };
                let origin = Arrival {
                    plot: u.plot,
                    turn: 0,
                    remaining,
                    unit_remaining: Some(remaining),
                    exit_cost: Mp::from_q8(if mp == 512 { 32 } else { 0 }),
                    embarked: u.embarked,
                    tunnel: false,
                    can_stop: true,
                    land_remaining: None,
                };
                let capacity = remaining.max(profile.maximum());
                let mut solo = PathScratch::default();
                let mut general = PathScratch::default();
                macro_rules! compare {
                    ($single:literal) => {
                        assert_eq!(
                            walk::<$single, true>(
                                &q,
                                &mut solo,
                                origin,
                                capacity,
                                None,
                                usize::MAX
                            ),
                            walk::<$single, false>(
                                &q,
                                &mut general,
                                origin,
                                capacity,
                                None,
                                usize::MAX
                            )
                        )
                    };
                }
                if bound == Some(1) {
                    compare!(true)
                } else {
                    compare!(false)
                }
                assert_eq!(solo.results, general.results);
                assert_eq!(solo.labels, general.labels);
                if goal.is_some() {
                    // The general loop waits for the goal to pop. Compare it
                    // with the solo cutoff on both frontier and revealed goals.
                    let player = state.players().get(actor).unwrap();
                    let all = &revealed_state.players().get(actor).unwrap().discovered;
                    let mut q = q;
                    // Cached terrain must use the same visibility as the
                    // projection. Keep the original uncached case as well.
                    let cached = Some(nav.map.costs(profile.lead).unwrap());
                    // Start beyond the frontier. An
                    // embarked arrival must keep its inferred domain even
                    // when the map assumes land. A pending exit charge
                    // instead uses the general frontier pricing rule.
                    q.nav = fog;
                    q.costs = cached;
                    q.goal = Some(to);
                    let mode = Projection {
                        ring: None,
                        policy: RoutePolicy::MOVE,
                        u,
                        state: &state,
                        prefer_land: true,
                        visible: &player.visible,
                        revealed: &player.discovered,
                    };
                    q.projection = Some(mode);
                    for embarked in [false, true] {
                        if embarked && !profile.lead.can_embark {
                            continue;
                        }
                        let start = Arrival {
                            plot: from,
                            embarked,
                            ..origin
                        };
                        assert!(ordered::walk::<true, false>(&q, &mut solo, start, &mode));
                        assert!(ordered::walk::<false, false>(
                            &q,
                            &mut general,
                            start,
                            &mode
                        ));
                        assert_eq!(solo.results, general.results);
                        assert_eq!(solo.results.len(), 1);
                        assert_eq!(solo.results[0].embarked, embarked);
                    }
                    for (view, costs, revealed, goal) in [
                        (nav, None, &player.discovered, PlotId::new(211)),
                        (fog, cached, &player.discovered, PlotId::new(211)),
                        (complete, cached, all, PlotId::new(211)),
                        (complete, cached, all, PlotId::new(57)),
                        (complete, cached, all, PlotId::new(318)),
                    ] {
                        q.nav = view;
                        q.costs = costs;
                        q.goal = Some(goal);
                        let mode = Projection { revealed, ..mode };
                        q.projection = Some(mode);
                        assert_eq!(
                            ordered::walk::<true, false>(&q, &mut solo, origin, &mode),
                            ordered::walk::<false, false>(&q, &mut general, origin, &mode)
                        );
                        assert_eq!(
                            solo.results,
                            general.results,
                            "seed {seed}, MP {mp}, goal {goal:?}, cached {}, revealed {}",
                            costs.is_some(),
                            revealed.contains(goal.index())
                        );
                    }
                }
            }
        }
    }
}
