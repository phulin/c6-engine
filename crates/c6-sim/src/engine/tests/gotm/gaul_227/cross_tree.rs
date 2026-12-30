//! Distinguish the private ownership chronology from discovery notifications.
use super::*;
use crate::state::{
    GovernmentReview,
    income::{CENT, TICK},
    intelligence::{Gossip, Occurrence},
};
use crate::{GameEvent, progression};
use c6_rules::boosts::Reward::{Eureka, Inspiration};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_cross_tree_research_before_the_launches() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    actions::contact(&mut w, 0);
    let tech = |key| r.techs.iter().find(|d| d.key == key).unwrap().kind;
    let civic = |key| r.civics.iter().find(|d| d.key == key).unwrap().kind;
    let theory = tech("scientific_theory");
    let robotics = tech("robotics");
    let enlightenment = civic("the_enlightenment");
    let global = civic("globalization");
    let synthetic = civic("synthetic_technocracy");
    for key in ["TECH_SCIENTIFIC_THEORY", "TECH_ROBOTICS"] {
        assert!(pair["eurekas"].as_array().unwrap().iter().any(|k| k == key));
    }
    for key in [
        "CIVIC_THE_ENLIGHTENMENT",
        "CIVIC_GLOBALIZATION",
        "CIVIC_SYNTHETIC_TECHNOCRACY",
        "CIVIC_ENVIRONMENTALISM",
        "CIVIC_NEAR_FUTURE_GOVERNANCE",
    ] {
        assert!(
            pair["inspirations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == key)
        );
    }
    let actions = pair["actions"].as_array().unwrap();
    let mut expected = vec![];
    let mut record = |turn, kind| {
        let (signal, key) = match kind {
            Gossip::Technology(t) => (
                "RESEARCH_TECH",
                format!("TECH_{}", r.tech(t).key.to_uppercase()),
            ),
            Gossip::Civic(c) => (
                "CULTUREVATE_CIVIC",
                format!("CIVIC_{}", r.civic(c).key.to_uppercase()),
            ),
            _ => unreachable!(),
        };
        let pos = actions
            .iter()
            .position(|row| row[0] == turn && row[1] == signal && row[2] == key)
            .unwrap();
        expected.push((turn, kind));
        pos
    };
    let reports = |w: &mut WorldMut<'_>| {
        let mut events = vec![];
        events.extend(w.runtime_mut().take_events());
        events
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    GameEvent::CivicCompleted { .. }
                        | GameEvent::TechCompleted { .. }
                        | GameEvent::ResearchBoosted { .. }
                )
            })
            .collect::<Vec<_>>()
    };
    // A one-tick shortfall makes the Eureka decisive. Only the order
    // of ownership and the closing flags are recorded.
    w.set_turn(139);
    let def = r.tech(theory);
    let cost = progression::scaled_research_cost(def.cost, def.era, w.state().world_era());
    let mut p = w.player_mut(A).unwrap();
    p.set_era(Era::Industrial);
    p.set_tech_queue(&[theory, robotics]);
    p.set_civic_queue(&[enlightenment, global, synthetic]);
    p.set_tech_progress_precise(theory.index(), i64::from(cost) * CENT - TICK);
    assert_eq!(
        record(139, Gossip::Civic(enlightenment)) + 1,
        record(139, Gossip::Technology(theory))
    );
    progression::grant_civic(&mut w, A, enlightenment);
    assert_eq!(
        reports(&mut w),
        [
            GameEvent::ResearchBoosted {
                player: A,
                reward: Eureka(theory),
                progress_before: cost / 100 - 1
            },
            GameEvent::TechCompleted {
                player: A,
                tech: theory
            },
            GameEvent::CivicCompleted {
                player: A,
                civic: enlightenment
            },
        ]
    );
    // The second chain spans three distinct dates. No additional
    // research is credited between these supplied discoveries.
    w.set_turn(204);
    w.player_mut(A).unwrap().set_era(Era::Information);
    record(204, Gossip::Civic(global));
    progression::grant_civic(&mut w, A, global);
    assert_eq!(
        reports(&mut w),
        [
            GameEvent::ResearchBoosted {
                player: A,
                reward: Eureka(robotics),
                progress_before: 0
            },
            GameEvent::CivicCompleted {
                player: A,
                civic: global
            },
        ]
    );
    w.set_turn(207);
    record(207, Gossip::Technology(robotics));
    progression::grant_technology(&mut w, A, robotics);
    assert_eq!(
        reports(&mut w),
        [
            GameEvent::ResearchBoosted {
                player: A,
                reward: Inspiration(synthetic),
                progress_before: 0
            },
            GameEvent::TechCompleted {
                player: A,
                tech: robotics
            },
        ]
    );
    w.set_turn(208);
    record(208, Gossip::Civic(synthetic));
    progression::grant_civic(&mut w, A, synthetic);
    assert_eq!(
        reports(&mut w),
        [GameEvent::CivicCompleted {
            player: A,
            civic: synthetic
        }]
    );
    let p = w.state().players().get(A).unwrap();
    assert_eq!((p.current_tech, p.current_civic), (None, None));
    assert_eq!(p.government_review, GovernmentReview::CivicUnlock);

    w.player_mut(A).unwrap().set_era(Era::Future);
    w.player_mut(A)
        .unwrap()
        .change_diplomatic_victory_points(num(&pair["turns"][213]["stats"]["DiploVP"]) as i32);
    for (turn, t, c) in [
        (214, tech("seasteads"), civic("environmentalism")),
        (
            218,
            tech("offworld_mission"),
            civic("global_warming_mitigation"),
        ),
    ] {
        w.set_turn(turn);
        assert_eq!(
            record(turn, Gossip::Technology(t)) + 1,
            record(turn, Gossip::Civic(c))
        );
        progression::grant_technology(&mut w, A, t);
        progression::grant_civic(&mut w, A, c);
        assert_eq!(
            reports(&mut w),
            [
                GameEvent::TechCompleted { player: A, tech: t },
                GameEvent::CivicCompleted {
                    player: A,
                    civic: c
                }
            ]
        );
        assert_eq!(
            pair["turns"][turn as usize]["stats"]["DiploVP"],
            w.state()
                .players()
                .get(A)
                .unwrap()
                .diplomatic_victory_points
        );
    }
    let actual = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|entry| match entry {
            Occurrence::Incident(item)
                if item.subject == A
                    && matches!(item.kind, Gossip::Technology(_) | Gossip::Civic(_)) =>
            {
                Some((item.turn, item.kind))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);

    // Three untouched boosts at ahead-of-world prices reproduce the
    // residual balances. This does not date their sources.
    let telecom = tech("telecommunications");
    assert!(progression::boost_tech(&mut w, A, telecom));
    assert_eq!(
        pair["tech_progress_q8"]["TECH_TELECOMMUNICATIONS"],
        w.state()
            .players()
            .get(A)
            .unwrap()
            .tech_progress_precise(telecom.index())
            / TICK
    );
    for key in ["class_struggle", "corporate_libertarianism"] {
        let c = civic(key);
        assert!(progression::boost_civic(&mut w, A, c));
        assert_eq!(
            pair["civic_progress_q8"][format!("CIVIC_{}", key.to_uppercase())],
            w.state()
                .players()
                .get(A)
                .unwrap()
                .civic_progress_precise(c.index())
                / TICK
        );
    }
}

#[test]
fn copied_research_keeps_ownership_votes_and_reverses_discovery_order() {
    use crate::state::reports::ResearchCompletion::{Civic, Technology};
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(8, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let player = minor(&mut w, CityState::HongKong);
    let civic = |key| r.civics.iter().find(|d| d.key == key).unwrap().kind;
    let global = civic("globalization");
    let synthetic = civic("synthetic_technocracy");
    let next = civic("environmentalism");
    let robotics = r.techs.iter().find(|d| d.key == "robotics").unwrap().kind;
    // A minor can copy research at cost minus one before its prerequisites.
    let mut p = w.player_mut(player).unwrap();
    p.insert_civic(civic("social_media"));
    p.set_civic_queue(&[global, synthetic, next]);
    p.set_current_tech(Some(robotics));
    p.set_tech_progress_precise(robotics.index(), (2155 * 120 - 100) * CENT);
    p.set_civic_progress_precise(synthetic.index(), (3000 * 120 - 100) * CENT);
    p.set_civic_progress_precise(global.index(), (2880 * 120 - 100) * CENT);
    p.set_culture_overflow_precise(3 * TICK);
    assert!(progression::boost_civic(&mut w, player, global));
    let p = w.state().players().get(player).unwrap();
    assert_eq!(p.government_review, GovernmentReview::None);
    assert!(p.policy_unlocked_this_turn);
    assert_eq!(p.current_civic, Some(next));
    assert_eq!(p.culture_overflow_precise(), 3 * TICK);
    assert_eq!(p.lifetime_culture_precise(), 200 * CENT);
    let mut order = [
        Civic {
            player,
            civic: global,
        },
        Technology {
            player,
            tech: robotics,
        },
        Civic {
            player,
            civic: synthetic,
        },
    ];
    assert_eq!(
        p.research_reports
            .iter()
            .map(|r| r.completion)
            .collect::<Vec<_>>(),
        order
    );
    assert!(!p.research_reports[0].known.contains(synthetic.index()));
    order.reverse();
    assert_eq!(
        w.runtime_mut()
            .take_events()
            .into_iter()
            .filter_map(|e| match e {
                crate::GameEvent::TechCompleted { player, tech } =>
                    Some(crate::state::reports::ResearchCompletion::Technology { player, tech }),
                crate::GameEvent::CivicCompleted { player, civic } =>
                    Some(crate::state::reports::ResearchCompletion::Civic { player, civic }),
                _ => None,
            })
            .collect::<Vec<_>>(),
        order
    );
}
