use super::*;
// Use the submitted sites to test event order. Acquiring the Oil tile
// before Young activates makes the discovery visible in the event stream.
#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the modifier object references"]
fn gotm_218_opening_person_actions() {
    use c6_rules::great_people::{
        actions::{Effect, Legacy},
        individuals,
    };
    use c6_rules::{Channel, GreatPersonClass};
    use c6_state::great_people::Past;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["person_actions"],
        serde_json::json!([
            "GREATPERSON_2INDUSTRIALMODERNTECHBOOSTS",
            "GREATPERSON_REVEAL_OIL",
            "GREATPERSON_CHING_SHIH_ACTIVE",
            "GREATPERSON_CHING_SHIH_ACTIVE_PLUNDER_BONUS"
        ])
    );
    let (r, i) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    w.set_active_player(a);
    w.set_turn(147);
    let capital =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(3733), String::new());
    let host =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(2880), String::new());
    assert_eq!(pair["end"]["plots"][2877]["r"], "RESOURCE_OIL");
    assert_eq!(
        pair["end"]["plots"][2877]["oc"],
        pair["end"]["plots"][2880]["oc"]
    );
    w.set_resource(p(2877), i.oil);
    w.claim_plot_for_city(host, p(2877));
    w.update_player_sight(a, |s, _, _| {
        s.discovered.insert(2877);
    });
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        capital,
        ProductionItem::District {
            kind: i.campus,
            plot: p(3649),
        },
    );
    let ship = world::spawn_unit(r, &mut w, a, i.caravel, p(2880), None);
    let bonus = |s: &GameState, id| {
        crate::modifiers::unit_bonus(
            r,
            s,
            s.units().get(id).unwrap(),
            Channel::PlunderYieldPercent,
        )
    };
    assert_eq!(bonus(w.state(), ship), 0);
    for (turn, key, plot) in [(140, "james_young", 3649), (143, "ching_shih", 3817)] {
        let (person, d) = individuals().find(|(_, d)| d.key == key).unwrap();
        let unit = world::spawn_unit(
            r,
            &mut w,
            a,
            r.great_people_units[d.class as usize].unwrap(),
            p(plot),
            None,
        );
        w.edit_unit(unit, |u| u.charges = d.action_charges);
        w.edit_great_people(|g| {
            g.past.push(Past {
                person,
                turn,
                cost: 545,
                recipient: Some((a, unit)),
            })
        });
        let rt = SimRuntime::rebuild(w.state());
        let plan =
            progression::great_people::actions::prepare(i, r, w.state(), &rt, a, unit).unwrap();
        let before = w.state().players().get(a).unwrap().gold_precise();
        let mut events = Vec::new();
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        events.clear();
        plan.apply(r, i, &mut w, &rt, a, &mut events);
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        let player = w.state().players().get(a).unwrap();
        if d.class == GreatPersonClass::Scientist {
            let mut reports = events.iter().filter(|e| {
                matches!(
                    e,
                    GameEvent::ResearchBoosted { .. } | GameEvent::ResourceDiscovered { .. }
                )
            });
            for _ in 0..2 {
                assert!(matches!(
                    reports.next(),
                    Some(GameEvent::ResearchBoosted {
                        reward: c6_rules::boosts::Reward::Eureka(_),
                        ..
                    })
                ));
            }
            assert_eq!(
                reports.next(),
                Some(&GameEvent::ResourceDiscovered {
                    player: a,
                    plot: p(2877),
                    resource: i.oil
                })
            );
            assert!(player.sees_resource(r.resource(i.oil)));
            assert!(!player.has_tech(r.resource(i.oil).reveal_tech.unwrap()));
        } else {
            assert_eq!(
                d.action().unwrap().effects,
                [Effect::Gold(500), Effect::Retire(Legacy::ChingPlunder)]
            );
            assert_eq!(player.gold_precise() - before, 500 * 6400);
            assert_eq!(bonus(w.state(), ship), 60);
            let admiral = world::spawn_unit(r, &mut w, a, i.great_admiral, p(2796), None);
            assert_eq!(bonus(w.state(), admiral), 0);
        }
    }
}
