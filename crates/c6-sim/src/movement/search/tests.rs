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
        w.player_mut(actor)
            .unwrap()
            .insert_tech(rules.embark_tech.unwrap());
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
