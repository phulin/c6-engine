//! Dated opening events. These supply completions, not the missing research orders.
use super::*;
use crate::progression::{self, government, religion};
use crate::state::income::TICK;
use c6_core::{BeliefId, GovernmentKind, ImprovementKind, ResourceKind, TechKind, UnitKind};

pub(super) fn advance(pair: &Value, w: &mut WorldMut<'_>, turn: u32, faith: i64) {
    let r = stock_rules();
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
                if tech == TechKind::BronzeWorking {
                    assert_eq!(turn, 41);
                    assert_eq!(economy::plot_yields(r, w.state(), iron, Some(A)).science, 0);
                }
                progression::grant_technology(w, A, tech);
                if tech == TechKind::BronzeWorking {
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
                progression::grant_civic(w, A, civic);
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
                religion::can_found_pantheon(r, w.state(), A, BeliefId::ReligiousSettlements)
                    .unwrap();
                religion::apply_found_pantheon(w, A, BeliefId::ReligiousSettlements);
                let p = w.state().players().get(A).unwrap();
                assert_eq!(p.faith_precise(), balance - 25 * 256 * TICK);
                assert_eq!(p.unit_built_count(UnitKind::Settler), 2);
            }
            _ => {}
        }
    }
    if !cards.is_empty() {
        assert_eq!(cards.len(), 2);
        government::validate_policies(r, w.state(), A, &cards).unwrap();
        let old = w.state().players().get(A).unwrap().active_policies.clone();
        for &kind in &old {
            government::retract_policy_modifiers(w, A, kind);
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
    let r = stock_rules();
    let mut state = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let site = PlotId::new(3338);
    for snapshot in ["start", "end"] {
        assert_eq!(pair[snapshot]["plots"][3338]["r"], "RESOURCE_ALUMINUM");
    }
    assert_eq!(pair["cities"][1]["plot"], 3338);
    assert_eq!(pair["cities"][1]["founded"], 27);
    assert_eq!(pair["end"]["plots"][3338]["oc"], pair["cities"][1]["id"]);
    w.set_resource(site, ResourceKind::Aluminum);
    for n in [0, 1] {
        let record = &pair["cities"][n];
        w.set_turn(num(&record["founded"]));
        crate::lifecycle::apply_found_city(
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
    let radio = r.resource(ResourceKind::Aluminum).reveal_tech.unwrap();
    assert_eq!(r.tech(radio).key, "radio");
    assert!(
        pair["actions"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!([170, "RESEARCH_TECH", "TECH_RADIO"]))
    );
    w.set_turn(170);
    let rate = |s: &GameState| {
        economy::stockpile::accumulation(r, s, s.players().get(A).unwrap())
            [ResourceKind::Aluminum.index()]
    };
    assert_eq!(rate(w.state()), 0);
    let before = w.state().players().get(A).unwrap().ages.era_score;
    progression::grant_technology(&mut w, A, radio);
    assert_eq!(rate(w.state()), 2);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.strategic_amount(ResourceKind::Aluminum), 1);
    assert_eq!(p.resource_rate(ResourceKind::Aluminum).extracted, 0);
    economy::collect_strategic_resources(&mut w, A);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Aluminum),
        3
    );
    let mut events = vec![];
    events.extend(w.runtime_mut().take_events());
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
                    resource: ResourceKind::Aluminum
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
    let r = stock_rules();
    for explored in [false, true] {
        let mut state = GameState::new(
            1,
            1,
            500,
            Board::new(10, 10, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        crate::lifecycle::apply_found_city(&mut w, A, UnitId::NONE, PlotId::new(44), String::new());
        let [neutral, bare, mine] = [11, 43, 45].map(PlotId::new);
        for plot in [neutral, bare, mine] {
            w.set_resource(plot, ResourceKind::Iron);
            if plot != bare {
                w.set_improvement(plot, ImprovementKind::Mine);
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
        p.set_tech_queue(&[
            TechKind::BronzeWorking,
            TechKind::IronWorking,
            TechKind::Pottery,
        ]);
        let cost = progression::scaled_research_cost(
            r.tech(TechKind::IronWorking).cost,
            Era::Classical,
            Era::Ancient,
        );
        p.set_tech_progress_precise(TechKind::IronWorking.index(), i64::from(cost) * 64 - TICK);
        progression::grant_technology(&mut w, A, TechKind::BronzeWorking);
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.remembered[neutral.index()].resource, ResourceKind::Iron);
        assert_eq!(p.strategic_amount(ResourceKind::Iron), i32::from(explored));
        assert_eq!(
            p.tech_boosts.contains(TechKind::IronWorking.index()),
            explored
        );
        assert_eq!(
            p.current_tech,
            Some(if explored {
                TechKind::Pottery
            } else {
                TechKind::IronWorking
            })
        );
        let completions: Vec<_> = w
            .runtime_mut()
            .take_events()
            .into_iter()
            .filter_map(|e| match e {
                crate::GameEvent::TechCompleted { player, tech } => {
                    Some(crate::state::reports::ResearchCompletion::Technology { player, tech })
                }
                crate::GameEvent::CivicCompleted { player, civic } => {
                    Some(crate::state::reports::ResearchCompletion::Civic { player, civic })
                }
                _ => None,
            })
            .filter_map(|d| match d {
                crate::state::reports::ResearchCompletion::Technology { tech, .. } => Some(tech),
                _ => None,
            })
            .collect();
        assert_eq!(
            completions,
            if explored {
                vec![TechKind::IronWorking, TechKind::BronzeWorking]
            } else {
                vec![TechKind::BronzeWorking]
            }
        );
        let sequence: Vec<_> = context
            .events()
            .iter()
            .filter_map(|d| match d {
                crate::GameEvent::ResourceDiscovered { plot, .. } => Some(*plot),
                crate::GameEvent::ResearchBoosted {
                    reward: c6_rules::boosts::Reward::Eureka(k),
                    ..
                } if *k == TechKind::IronWorking => Some(PlotId::NONE),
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

#[test]
#[ignore = "requires volcanoes_227.py with the two Player Units vectors"]
fn gotm_227_pantheon_and_civilian_prices() {
    let pair = pair();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let c = &pair["cities"][0];
    w.set_turn(num(&c["founded"]));
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(num(&c["plot"])),
        String::new(),
    );
    let dates: Vec<_> = pair["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x[1] == "TRAIN_SETTLER")
        .map(|x| num(&x[0]))
        .collect();
    assert_eq!(&dates[..3], &[24, 27, 46]);
    assert_eq!(dates.len(), 13);
    assert_eq!(pair["totals"]["UnitsTrainedByType"]["UNIT_SETTLER"], 14);
    // Supply one constructed copy on 24 and a waiting order behind a Monument.
    // The dated signals do not identify the origin of every Settler.
    w.player_mut(A).unwrap().record_training(UnitKind::Settler);
    w.set_turn(27);
    let pop = num(&report(&pair, c)["Population"]["27"]) as u16;
    w.edit_city(city, |c| c.population = pop);
    order(
        &mut w,
        city,
        ProductionItem::Building(c6_core::BuildingKind::Monument),
    );
    let item = ProductionItem::Unit(UnitKind::Settler);
    let cost = economy::production_cost_hundredths(r, w.state(), A, item);
    assert_eq!(cost, 11000);
    economy::queue::place_order(
        &mut w,
        city,
        crate::state::ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        true,
    );
    let earned: i64 = pair["graphs"]["FAITHPERTURN"].as_array().unwrap()[..27]
        .iter()
        .map(|x| (x[1].as_f64().unwrap() * 256.) as i64)
        .sum();
    assert_eq!(earned, 7066);
    w.player_mut(A).unwrap().set_faith_precise(earned * TICK);
    assert!(
        economy::faith_purchase_cost_hundredths(r, w.state(), city, UnitKind::Settler).is_err()
    );
    w.set_pantheon_founder(Some(A));
    religion::can_found_pantheon(r, w.state(), A, BeliefId::ReligiousSettlements).unwrap();
    religion::apply_found_pantheon(&mut w, A, BeliefId::ReligiousSettlements);
    assert_eq!(
        w.state().players().get(A).unwrap().faith_precise(),
        666 * TICK
    );
    let capital = w.state().cities().get(city).unwrap();
    assert_eq!((capital.population, capital.queue[1].cost), (pop, 14000));
    // Supply the final research counts. Only the larger completion percentage
    // enters the Trader price, independent of the particular discoveries.
    let last = &pair["turns"][220];
    let mut p = w.player_mut(A).unwrap();
    for t in r.techs.iter().take(num(&last["techs"]) as usize) {
        p.insert_tech(t.kind);
    }
    for t in r.civics.iter().take(num(&last["civics"]) as usize) {
        p.insert_civic(t.kind);
    }
    for (name, kind, count, price) in [
        ("SETTLER", UnitKind::Settler, 12, 440),
        ("BUILDER", UnitKind::Builder, 97, 438),
        ("TRADER", UnitKind::Trader, 15, 156),
    ] {
        let row = &pair["civilian_costs"][name];
        assert_eq!(row[0], count);
        assert_eq!(row[1], price);
        let mut p = w.player_mut(A).unwrap();
        for _ in p.unit_built_count(kind)..count {
            p.record_training(kind);
        }
        assert_eq!(economy::current_unit_cost(r, w.state(), A, kind), price);
    }
}

#[test]
fn strategic_discovery_credits_completed_sources_before_stockpile_trim() {
    let r = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let [center, campus, mine, damaged] = [44, 43, 45, 54].map(PlotId::new);
    let city = crate::lifecycle::apply_found_city(&mut w, A, UnitId::NONE, center, String::new());
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Campus,
            plot: campus,
        },
    );
    let district = w.state().board().district(campus).unwrap();
    for plot in [center, campus, mine, damaged] {
        w.set_resource(plot, ResourceKind::Aluminum);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot.index());
        });
    }
    for plot in [mine, damaged] {
        w.set_improvement(plot, ImprovementKind::Mine);
    }
    w.set_improvement_pillaged(damaged, true);
    w.player_mut(A).unwrap().strategic_stock_mut()[ResourceKind::Aluminum.index()] = 50;
    for (complete, pillaged, credit, rate) in [
        (false, false, 2, 6),
        (true, true, 2, 4),
        (true, false, 3, 6),
    ] {
        let mut branch = state.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = branch.world_mut(&mut context);
        w.edit_district(district, |d| {
            d.completed = complete;
            d.pillaged = pillaged;
        });
        crate::progression::grant_technology(
            &mut w,
            A,
            r.resource(ResourceKind::Aluminum).reveal_tech.unwrap(),
        );
        let p = w.state().players().get(A).unwrap();
        assert_eq!(p.strategic_amount(ResourceKind::Aluminum), 50 + credit);
        assert_eq!(
            economy::stockpile::accumulation(r, w.state(), p)[ResourceKind::Aluminum.index()],
            rate
        );
        economy::stockpile::trim(&mut w, A);
        assert_eq!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Aluminum),
            50
        );
    }
}
