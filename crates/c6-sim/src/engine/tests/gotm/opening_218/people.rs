use super::*;
use c6_core::{ResourceKind, UnitKind};
// Use the submitted sites to test event order. Acquiring the Oil tile
// before Young activates makes the discovery visible in the event stream.
#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the modifier object references"]
fn gotm_218_opening_person_actions() {
    use crate::state::great_people::Past;
    use c6_rules::great_people::{
        actions::{Effect, Legacy},
        individuals,
    };
    use c6_rules::{Channel, GreatPersonClass};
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
    let r = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    w.set_active_player(a);
    w.set_turn(147);
    let capital =
        crate::lifecycle::apply_found_city(&mut w, a, UnitId::NONE, p(3733), String::new());
    let host = crate::lifecycle::apply_found_city(&mut w, a, UnitId::NONE, p(2880), String::new());
    assert_eq!(pair["end"]["plots"][2877]["r"], "RESOURCE_OIL");
    assert_eq!(
        pair["end"]["plots"][2877]["oc"],
        pair["end"]["plots"][2880]["oc"]
    );
    w.set_resource(p(2877), ResourceKind::Oil);
    w.claim_plot_for_city(host, p(2877));
    w.update_player_sight(a, |s, _, _| {
        s.discovered.insert(2877);
    });
    economy::complete_item(
        &mut w,
        capital,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Campus,
            plot: p(3649),
        },
    );
    let ship = world::spawn_unit(&mut w, a, UnitKind::Caravel, p(2880), None);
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
        let plan = progression::great_people::actions::prepare(
            crate::World::from_parts(r, w.state(), &rt),
            a,
            unit,
        )
        .unwrap();
        let before = w.state().players().get(a).unwrap().gold_precise();
        let mut events = Vec::new();
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        events.clear();
        plan.apply(&mut w, a, &mut events);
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
                    resource: ResourceKind::Oil
                })
            );
            assert!(player.sees_resource(r.resource(ResourceKind::Oil)));
            assert!(!player.has_tech(r.resource(ResourceKind::Oil).reveal_tech.unwrap()));
        } else {
            assert_eq!(
                d.action().unwrap().effects,
                [Effect::Gold(500), Effect::Retire(Legacy::ChingPlunder)]
            );
            assert_eq!(player.gold_precise() - before, 500 * 6400);
            assert_eq!(bonus(w.state(), ship), 60);
            let admiral = world::spawn_unit(&mut w, a, UnitKind::GreatAdmiral, p(2796), None);
            assert_eq!(bonus(w.state(), admiral), 0);
        }
    }
}

#[test]
#[ignore = "requires the unit records in C6_GOTM_218_OPENING"]
fn gotm_218_opening_admiral_retirements() {
    use crate::state::great_people::Past;
    use c6_rules::MilitaryFormation::{Corps, Single};
    use c6_rules::great_people::{
        actions::{Effect::*, Legacy::IroncladCoal, Reinforcement::Ironclad},
        individuals,
    };
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["admiral_stacks"],
        serde_json::json!([
            [10, 2045, -1],
            [43, 2045, 1],
            [33, 2629, 0],
            [44, 2629, 1],
            [69, 2629, -1]
        ])
    );
    let admiral = |key: &str| individuals().find(|(_, d)| d.key == key).unwrap();
    // Both modifiers attach to the retiring unit, in ModifierId order.
    assert_eq!(
        admiral("ferdinand_magellan").1.action().unwrap().effects,
        &[Gold(300), CopyResource]
    );
    assert_eq!(
        admiral("yi_sun_sin").1.action().unwrap().effects,
        &[Retire(IroncladCoal), Spawn(Ironclad, true)]
    );

    let r = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    w.set_turn(147);
    w.set_active_player(a);
    let (person, d) = admiral("gaius_duilius");
    let unit = world::spawn_unit(&mut w, a, UnitKind::GreatAdmiral, p(2045), None);
    w.edit_unit(unit, |u| u.charges = d.action_charges);
    w.edit_great_people(|g| {
        g.past.push(Past {
            person,
            turn: 78,
            cost: 60,
            recipient: Some((a, unit)),
        })
    });
    let jong = r
        .units
        .iter()
        .find(|d| d.key == "indonesian_jong")
        .unwrap()
        .kind;
    let fleet = world::spawn_unit(&mut w, a, jong, p(2045), None);
    w.edit_unit(fleet, |u| u.formation = Corps);
    let archer = world::spawn_unit(&mut w, a, UnitKind::Archer, p(2629), None);
    w.edit_unit(archer, |u| u.embarked = true);
    let other = world::spawn_unit(&mut w, a, jong, p(2629), None);
    w.edit_unit(other, |u| u.formation = Corps);
    let plan = |s: &GameState| {
        progression::great_people::actions::prepare(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            a,
            unit,
        )
    };
    assert!(plan(w.state()).is_none());

    // Replace Nelson with Gaius on the other fleet. Neither this swap
    // nor a retirement is recorded. The Archer alone lacks the domain.
    w.move_unit(unit, p(2629));
    w.move_unit(other, p(2628));
    assert!(plan(w.state()).is_none());
    w.move_unit(other, p(2629));
    let before = w.state().players().get(a).unwrap().ages.era_score;
    plan(w.state()).unwrap().apply(&mut w, a, &mut Vec::new());
    assert!(w.state().units().get(unit).is_none());
    assert_eq!(w.state().units().get(other).unwrap().formation, Corps);
    assert_eq!(w.state().units().get(archer).unwrap().formation, Single);
    assert_eq!(w.state().players().get(a).unwrap().ages.era_score, before);
}
