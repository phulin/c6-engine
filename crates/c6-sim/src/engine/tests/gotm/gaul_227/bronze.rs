//! Dated opening events. These supply completions, not the missing research orders.
use super::*;
use crate::progression::{self, government, religion};
use c6_state::income::TICK;

pub(super) fn advance(pair: &Value, w: &mut WorldMut<'_>, turn: u32, faith: i64) {
    let (r, i) = stock_rules();
    let rows = pair["actions"].as_array().unwrap();
    let p = w.state().players().get(A).unwrap();
    let report = &pair["turns"][turn as usize - 1];
    assert_eq!(report["techs"], p.techs.count());
    assert_eq!(report["civics"], p.civics.count());
    let balance = p.faith_precise() + faith * TICK;
    w.player_mut(A).unwrap().set_faith_precise(balance);
    let mut cards = vec![];
    for row in rows.iter().filter(|x| x[0] == turn) {
        let key = |prefix: &str| {
            row[2]
                .as_str()
                .unwrap()
                .strip_prefix(prefix)
                .unwrap()
                .to_lowercase()
        };
        match row[1].as_str().unwrap() {
            "RESEARCH_TECH" => {
                let name = key("TECH_");
                let tech = r.techs.iter().find(|d| d.key == name).unwrap().kind;
                assert!(progression::can_research_tech(r, w.state(), A, tech));
                let iron = PlotId::new(3504);
                if tech == i.bronze_working {
                    assert_eq!(turn, 41);
                    assert_eq!(economy::plot_yields(r, w.state(), iron, Some(A)).science, 0);
                }
                progression::grant_technology(r, w, A, tech);
                if tech == i.bronze_working {
                    assert_eq!(
                        economy::plot_yields(r, w.state(), iron, Some(A)).science,
                        100
                    );
                }
            }
            "CULTUREVATE_CIVIC" => {
                let name = key("CIVIC_");
                let civic = r.civics.iter().find(|d| d.key == name).unwrap().kind;
                assert!(progression::can_research_civic(r, w.state(), A, civic));
                progression::grant_civic(r, w, A, civic);
            }
            "POLICY_ENACTED" => {
                let name = key("POLICY_");
                cards.push(r.policies.iter().find(|d| d.key == name).unwrap().kind);
            }
            "CREATE_PANTHEON" => {
                assert_eq!(turn, 27);
                assert_eq!(row[2], "BELIEF_RELIGIOUS_SETTLEMENTS");
                // Supply the opportunity. Other players' balances are unknown.
                w.set_pantheon_founder(Some(A));
                religion::can_found_pantheon(r, w.state(), A, i.belief_religious_settlements)
                    .unwrap();
                religion::apply_found_pantheon(w, A, i.belief_religious_settlements);
                let p = w.state().players().get(A).unwrap();
                assert_eq!(p.faith_precise(), balance - 25 * 256 * TICK);
                assert_eq!(p.unit_built_count(i.settler), 2);
            }
            _ => {}
        }
    }
    if !cards.is_empty() {
        assert_eq!(cards.len(), 2);
        government::validate_policies(r, w.state(), A, &cards).unwrap();
        let old = w.state().players().get(A).unwrap().active_policies.clone();
        for &kind in &old {
            government::retract_policy_modifiers(r, w, A, kind);
        }
        let mut p = w.player_mut(A).unwrap();
        p.active_policies_mut().clear();
        p.active_policies_mut().extend(cards);
    }
}

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_radio_at_the_second_center() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let site = PlotId::new(3338);
    for snapshot in ["start", "end"] {
        assert_eq!(pair[snapshot]["plots"][3338]["r"], "RESOURCE_ALUMINUM");
    }
    assert_eq!(pair["cities"][1]["plot"], 3338);
    assert_eq!(pair["cities"][1]["founded"], 27);
    assert_eq!(pair["end"]["plots"][3338]["oc"], pair["cities"][1]["id"]);
    w.set_resource(site, i.aluminum);
    for n in [0, 1] {
        let record = &pair["cities"][n];
        w.set_turn(num(&record["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&record["plot"])),
            String::new(),
        );
    }
    w.update_player_sight(A, |p, _, _| {
        p.discovered.insert(site.index());
    });
    let radio = r.resource(i.aluminum).reveal_tech.unwrap();
    assert_eq!(r.tech(radio).key, "radio");
    assert!(
        pair["actions"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!([170, "RESEARCH_TECH", "TECH_RADIO"]))
    );
    w.set_turn(170);
    let rate = |s: &GameState| {
        economy::stockpile::accumulation(r, s, s.players().get(A).unwrap())[i.aluminum.index()]
    };
    assert_eq!(rate(w.state()), 0);
    let before = w.state().players().get(A).unwrap().ages.era_score;
    progression::grant_technology(r, &mut w, A, radio);
    assert_eq!(rate(w.state()), 2);
    let mut events = vec![];
    crate::engine::turn::income::report_progress(&mut w, &mut events);
    let media = r
        .civics
        .iter()
        .find(|d| d.key == "mass_media")
        .unwrap()
        .kind;
    assert!(
        events.windows(4).any(|e| e
            == [
                crate::GameEvent::ResourceDiscovered {
                    player: A,
                    plot: site,
                    resource: i.aluminum
                },
                // This isolated branch has no earlier Modern technology.
                crate::GameEvent::EraScoreAwarded {
                    player: A,
                    points: 2,
                    total: before + 2,
                    dedication: None
                },
                crate::GameEvent::ResearchBoosted {
                    player: A,
                    reward: c6_rules::boosts::Reward::Inspiration(media),
                    progress_before: 0
                },
                crate::GameEvent::TechCompleted {
                    player: A,
                    tech: radio
                },
            ]),
        "{events:?}"
    );
}

#[test]
fn discovery_checks_each_explored_owned_mine_before_its_report() {
    let (r, i) = stock_rules();
    for explored in [false, true] {
        let mut state = GameState::new(
            1,
            1,
            500,
            Board::new(10, 10, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(44),
            String::new(),
        );
        let [neutral, bare, mine] = [11, 43, 45].map(PlotId::new);
        for plot in [neutral, bare, mine] {
            w.set_resource(plot, i.iron);
            if plot != bare {
                w.set_improvement(plot, i.mine);
            }
        }
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(neutral.index());
            p.discovered.insert(bare.index());
            if explored {
                p.discovered.insert(mine.index());
            }
        });
        let mut p = w.player_mut(A).unwrap();
        p.set_tech_queue(&[i.bronze_working, i.iron_working, i.pottery]);
        let cost = progression::scaled_research_cost(
            r.tech(i.iron_working).cost,
            Era::Classical,
            Era::Ancient,
        );
        p.set_tech_progress_precise(i.iron_working.index(), i64::from(cost) * 64 - TICK);
        progression::grant_technology(r, &mut w, A, i.bronze_working);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.remembered[neutral.index()].resource, i.iron);
        assert_eq!(p.tech_boosts.contains(i.iron_working.index()), explored);
        assert_eq!(
            p.current_tech,
            Some(if explored { i.pottery } else { i.iron_working })
        );
        let completions: Vec<_> = w
            .take_research_completions()
            .filter_map(|d| match d {
                c6_state::delta::ResearchCompletion::Technology { tech, .. } => Some(tech),
                _ => None,
            })
            .collect();
        assert_eq!(
            completions,
            if explored {
                vec![i.iron_working, i.bronze_working]
            } else {
                vec![i.bronze_working]
            }
        );
        let sequence: Vec<_> = log
            .entries()
            .iter()
            .filter_map(|d| match d {
                c6_state::Delta::ResourceDiscovered { plot, .. } => Some(*plot),
                c6_state::Delta::ResearchBoosted {
                    reward: c6_rules::boosts::Reward::Eureka(k),
                    ..
                } if *k == i.iron_working => Some(PlotId::NONE),
                _ => None,
            })
            .collect();
        assert_eq!(
            sequence,
            if explored {
                vec![bare, PlotId::NONE, mine]
            } else {
                vec![bare]
            }
        );
    }
}
