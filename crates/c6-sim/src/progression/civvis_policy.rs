//! Replay the Standard Chiefdom price clock and card pool in the stock Duel.
use super::*;
use crate::{Command, ProgressionOrder};
use c6_core::{CivicKind, PolicyKind, TechKind};
use serde::Deserialize;

#[derive(Deserialize)]
struct Window {
    made: bool,
    unlock_cost: i64,
}

#[derive(Deserialize)]
struct Poll {
    turn: u32,
    frame: u32,
    techs: Vec<String>,
    civics: Vec<String>,
    policies: Vec<String>,
    available_policies: Vec<String>,
    policy_slots: u8,
    policy_change: Window,
    dark_age: bool,
    world_era: u8,
}

fn install_opening(s: GameState) -> GameState {
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(
        ROME,
        Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
        }),
    )
    .unwrap();
    sim.snapshot()
}

#[test]
fn first_deck_and_later_civic_preserve_the_price_clock() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(17);
    w.player_facts_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::AnimalHusbandry.index());
    grant_civic(&mut w, ROME, CivicKind::CodeOfLaws);
    s = install_opening(s);
    let mut w = s.world_mut(&mut context);
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 0);
    w.player_mut(ROME).unwrap().policy_unlocked_this_turn = false;
    w.set_turn(18);
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 10500);
    w.set_turn(23);
    w.player_facts_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Archery.index());
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 6000);
    w.set_turn(27);
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 2000);
    w.set_turn(31);
    w.player_facts_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 2500);
    w.set_turn(40);
    w.player_facts_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Pottery.index());
    w.set_turn(42);
    grant_civic(&mut w, ROME, CivicKind::ForeignTrade);
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 0);
    w.player_mut(ROME).unwrap().policy_unlocked_this_turn = false;
    w.set_turn(43);
    assert_eq!(policy_unlock_cost(r, w.state(), ROME), 2500);
}

#[test]
#[ignore = "python3 scripts/native/civvis_policy.py supplies external CIVVIS polls"]
fn recorded() {
    let r = stock_rules();
    let [opening, dark]: [Vec<Poll>; 2] =
        serde_json::from_str(&std::env::var("CIVVIS_POLICY").unwrap()).unwrap();
    assert_eq!((opening.len(), dark.len()), (102, 6));
    for (start, polls) in [(1, opening), (66, dark)] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let mut previous = (start - 1, 0);
        for poll in polls {
            let key = (poll.turn, poll.frame);
            assert!(key == (previous.0 + 1, 0) || key == (previous.0, previous.1 + 1));
            let mut w = s.world_mut(&mut context);
            w.set_turn(poll.turn);
            if poll.turn != previous.0 {
                w.player_mut(ROME).unwrap().policy_unlocked_this_turn = false;
            }
            previous = key;
            w.set_world_era(match poll.world_era {
                0 => Era::Ancient,
                1 => Era::Classical,
                _ => panic!("unexpected era at {key:?}"),
            });
            w.edit_age(ROME, |a| {
                a.age = if poll.dark_age {
                    Age::Dark
                } else {
                    Age::Normal
                }
            });
            for tech in &poll.techs {
                let name = tech.strip_prefix("TECH_").unwrap().to_ascii_lowercase();
                let kind = r.techs.iter().find(|t| t.key == name).unwrap().kind;
                w.player_facts_mut(ROME).unwrap().techs.insert(kind.index());
            }
            for civic in &poll.civics {
                let name = civic.strip_prefix("CIVIC_").unwrap().to_ascii_lowercase();
                let kind = r.civics.iter().find(|c| c.key == name).unwrap().kind;
                if start == 1 {
                    grant_civic(&mut w, ROME, kind);
                } else {
                    w.player_facts_mut(ROME)
                        .unwrap()
                        .civics
                        .insert(kind.index());
                }
            }
            match key {
                (17, 1) => s = install_opening(s),
                // This excerpt begins mid-game. A raw Lua request bypassed
                // the UI fee on 67/1. Seed its result, never execute the bypass.
                (66, 0) | (67, 1) => {
                    let p = w.player_mut(ROME).unwrap();
                    *p.active_policies_mut() = poll
                        .policies
                        .iter()
                        .map(|key| {
                            let name = key.strip_prefix("POLICY_").unwrap().to_ascii_lowercase();
                            r.policies.iter().find(|d| d.key == name).unwrap().kind
                        })
                        .collect();
                    if key == (67, 1) {
                        p.last_policy_change = Some(67);
                    }
                }
                _ => {}
            }
            let player = s.players().get(ROME).unwrap();
            assert_eq!(player.government, c6_core::GovernmentKind::Chiefdom);
            let slots = government::policy_slots(r, &s, player);
            assert_eq!(slots.iter().sum::<u8>(), poll.policy_slots, "{key:?}");
            let mut pool: Vec<_> = r
                .policies
                .iter()
                .filter(|d| government::eligible(r, &s, player, d))
                .map(|d| format!("POLICY_{}", d.key.to_ascii_uppercase()))
                .collect();
            pool.sort();
            assert_eq!(pool, poll.available_policies, "{key:?}");
            // Same-turn exports during the pending opening submission still
            // list the old deck. The first confirmed readback is turn 18.
            if !matches!(key, (17, 1 | 2)) {
                let cards: Vec<_> = player
                    .active_policies
                    .iter()
                    .map(|&k| format!("POLICY_{}", r.policy(k).key.to_ascii_uppercase()))
                    .collect();
                assert_eq!(cards, poll.policies, "{key:?}");
            }
            assert_eq!(
                player.last_policy_change == Some(poll.turn),
                poll.policy_change.made,
                "{key:?}"
            );
            // The second excerpt's preceding swap turn is unobserved.
            if start == 1 || key >= (67, 1) {
                assert_eq!(
                    policy_unlock_cost(r, &s, ROME),
                    100 * poll.policy_change.unlock_cost,
                    "{key:?}"
                );
            }
        }
    }
}
