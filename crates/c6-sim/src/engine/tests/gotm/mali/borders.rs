//! The T239 Border Control ballot and a controlled capture on the Babylon frontier.
use super::*;
use crate::diplomacy::congress;
use crate::state::congress::{Issue, Resolution, Target, Vote};
use c6_core::ImprovementKind;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_border_control_supplies_improvements_before_reassignment() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mali = PlayerId::new(0);
    let babylon = PlayerId::new(1);
    let camp = PlotId::new(2120);
    let final_map = &pair["end"]["plots"];
    assert_eq!(final_map[1950]["saved_owner"], 1);
    assert_eq!(final_map[2036]["saved_owner"], 1);
    assert_eq!(final_map[2120]["saved_owner"], 0);
    assert_eq!(final_map[2120]["im"], "IMPROVEMENT_CAMP");
    assert_eq!(final_map[2120]["r"], "RESOURCE_TRUFFLES");
    let truffles = r
        .resources
        .iter()
        .find(|k| k.key.eq_ignore_ascii_case("truffles"))
        .unwrap()
        .kind;
    assert!(
        pair["ownership"]["TOTALDISTRICTSBUILT"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["turn"] == 240 && e["seat"] == 0 && e["count"] == 1)
    );
    // The completion counter doesn't name the district. Use a saved Holy
    // Site and supply the camp's earlier ownership and damage as controls.
    for (ballot, damaged) in [(false, false), (true, false), (true, true)] {
        let mut s = opening(&pair, Leader::MansaMusa);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let home = shows::found(&mut w, mali, 2288);
        let other = shows::found(&mut w, babylon, 1950);
        let site = PlotId::new(2121);
        w.transfer_territory(home, site);
        w.transfer_territory(other, PlotId::new(2036));
        w.transfer_territory(other, camp);
        w.set_feature(site, Feature::None);
        w.set_feature(camp, Feature::None);
        w.set_resource(camp, truffles);
        w.set_improvement(camp, ImprovementKind::Camp);
        if damaged {
            w.set_improvement_pillaged(camp, true);
        }
        economy::reconcile_resource_changes(&mut w);
        let amenities =
            |s: &GameState| [home, other].map(|id| s.cities().get(id).unwrap().luxury_amenities);
        let supply = i16::from(!damaged);
        assert_eq!(amenities(w.state()), [0, supply]);
        w.set_turn(239);
        if ballot {
            let stats = &pair["turns"][238]["stats"];
            w.player_mut(mali)
                .unwrap()
                .change_diplomatic_favor(num(&stats["Favor"]) as i32);
            w.player_mut(mali)
                .unwrap()
                .change_diplomatic_victory_points(num(&stats["DiploVP"]) as i32);
            w.player_mut(mali)
                .unwrap()
                .record_diplomatic_victory_points();
            w.edit_congress(|c| c.agenda = vec![Issue::BorderControl]);
            for id in (0..8).map(PlayerId::new) {
                let vote = Vote {
                    choice: Resolution {
                        target: Target::Borders(id),
                        support: true,
                    },
                    votes: if id == mali { 2 } else { 1 },
                };
                congress::validate(w.state(), id, vote).unwrap();
                congress::cast(&mut w, id, vote);
            }
            congress::resolve(&mut w);
            let mut events = Vec::new();
            congress::report_points(&mut w, mali);
            events.extend(w.runtime_mut().take_events());
            assert_eq!(
                events,
                [GameEvent::DiplomaticVictoryPointsChanged {
                    player: mali,
                    change: 1
                }]
            );
            let p = w.state().players().get(mali).unwrap();
            assert_eq!(p.diplomatic_favor, 77);
            assert_eq!(
                pair["turns"][239]["stats"]["DiploVP"],
                p.diplomatic_victory_points
            );
        }
        w.set_turn(240);
        republic::district(
            &pair,
            &mut w,
            home,
            2121,
            c6_core::DistrictKind::HolySite,
            "DISTRICT_HOLY_SITE",
        );
        let b = w.state().board();
        assert_eq!(b.city_owner(camp), Some(if ballot { home } else { other }));
        assert_eq!(b.improvement(camp), Some(ImprovementKind::Camp));
        assert_eq!(b.is_improvement_pillaged(camp), damaged);
        assert_eq!(
            amenities(w.state()),
            if ballot { [supply, 0] } else { [0, supply] }
        );
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_congress_reports_from_observed_balances() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let player = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut changes = vec![];
    // Feed consecutive observations without assigning the intervening
    // changes to particular turns within an activation or to specific deals.
    for sample in pair["turns"].as_array().unwrap() {
        let stats = &sample["stats"];
        let mut p = w.player_mut(player).unwrap();
        p.set_diplomatic_victory_points(num(&stats["DiploVP"]) as i32);
        p.set_diplomatic_favor(num(&stats["Favor"]) as i32);
        p.record_favor_at_activation();
        let mut events = vec![];
        congress::report_points(&mut w, player);
        events.extend(w.runtime_mut().take_events());
        for event in events {
            changes.push((num(&sample["turn"]), event));
        }
    }
    assert_eq!(
        changes,
        [(90, 2), (150, 2), (180, 1), (210, 1), (239, 1), (240, 1)].map(|(t, change)| (
            t,
            GameEvent::DiplomaticVictoryPointsChanged { player, change }
        ))
    );
    assert_eq!(
        w.state()
            .players()
            .get(player)
            .unwrap()
            .lifetime_favor_gained,
        1386
    );
}

#[test]
fn congress_activation_counts_opening_civic_rewards_before_cities() {
    let r = stock_rules();
    let player = PlayerId::new(1);
    let mut context = crate::SimRuntime::setup();
    for civic in r
        .civics
        .iter()
        .filter(|c| c.favor != 0 || c.victory_points != 0)
    {
        let mut state = crate::engine::tests::duel_cities::duel();
        let cost = crate::progression::civic_cost(&state, civic);
        let mut w = state.world_mut(&mut context);
        let mut p = w.player_mut(player).unwrap();
        p.set_current_civic(Some(civic.kind));
        p.set_culture_overflow(cost);
        p.change_diplomatic_favor(11);
        p.record_favor_at_activation();
        p.change_diplomatic_favor(-7);
        p.change_diplomatic_victory_points(2);
        p.record_diplomatic_victory_points();
        p.change_diplomatic_victory_points(-2);
        let mut sim = Simulator::from_snapshot(state);
        let mut events = vec![];
        sim.finish_activation(PlayerId::new(0));
        events.extend(sim.runtime_mut().take_events());
        let completion = events
            .iter()
            .position(|e| {
                *e == GameEvent::CivicCompleted {
                    player,
                    civic: civic.kind,
                }
            })
            .unwrap();
        let change = i32::from(civic.victory_points) - 2;
        let notice = GameEvent::DiplomaticVictoryPointsChanged { player, change };
        assert!(completion < events.iter().position(|e| *e == notice).unwrap());
        let p = sim.state().players().get(player).unwrap();
        assert_eq!(p.new_favor, civic.favor - 7);
        assert_eq!(p.lifetime_favor_gained, 11 + (civic.favor - 7).max(0));
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
        let mut restored: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut w = restored.world_mut(&mut context);
        let mut events = vec![];
        congress::report_points(&mut w, player);
        events.extend(w.runtime_mut().take_events());
        assert!(events.is_empty());
    }
}
