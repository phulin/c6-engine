//! The gossip ledger supplies enactments, not a complete policy loadout.
use super::*;
use crate::state::{
    PolicyPlacement, PolicyPosition,
    intelligence::{Contact, Gossip, Source},
    reports::GovernmentEvent::*,
};
use crate::{Command, GameEvent, ProgressionOrder, Simulator};
use c6_core::{PolicyKind, UnitKind};
use c6_rules::{Era, PolicySlotKind::Wildcard};

const OWNER: PlayerId = PlayerId::new(0);
const OTHER: PlayerId = PlayerId::new(1);

fn fixture(turn: u32) -> GameState {
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (owner, center) in [(OWNER, 3733), (OTHER, 2482)] {
        lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
    }
    w.set_turn(turn);
    w.set_met(OWNER, OTHER);
    w.edit_intelligence(|intel| {
        intel.record(
            OTHER,
            OWNER,
            Contact {
                since: 1,
                level: 2,
                source: Some(Source::Alliance),
                citizen: None,
            },
        )
    });
    s
}

#[test]
#[ignore = "requires scripts/gotm/actions_218.py output"]
fn gotm_218_policy_occurrences_follow_command_order() {
    let rows: Vec<Value> = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_ACTIONS").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut prior = c6_core::GovernmentKind::Chiefdom;
    let mut total = 0;
    // Independent turn controls. Supply only the prerequisites for the
    // reported additions, without inferring omitted cards or removals.
    for turn in 39..=118 {
        let names: Vec<_> = rows
            .iter()
            .filter(|v| v["turn"] == turn)
            .filter_map(|v| v["name"].as_str())
            .collect();
        if names.is_empty() {
            continue;
        }
        let mut s = fixture(turn);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut p = w.player_mut(OWNER).unwrap();
        p.set_government(prior);
        p.set_policy_unlocked_this_turn(true);
        p.set_era(match turn {
            39..=47 => Era::Ancient,
            48..=85 => Era::Classical,
            86..=95 => Era::Medieval,
            _ => Era::Renaissance,
        });
        let mut cards = vec![];
        for name in names {
            let (category, key) = name.split_once('_').unwrap();
            let key = key.to_lowercase();
            if category == "GOVERNMENT" {
                assert!(cards.is_empty());
                let def = r.governments.iter().find(|g| g.key == key).unwrap();
                prior = def.kind;
                p.insert_civic(def.prereq_civic.unwrap());
            } else {
                let def = r.policies.iter().find(|d| d.key == key).unwrap();
                p.insert_civic(def.prereq_civic.unwrap());
                cards.push(def.kind);
            }
        }
        let change = p.government != prior;
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        if change {
            sim.execute(
                OWNER,
                Command::Progression(ProgressionOrder::SetGovernment { government: prior }),
            )
            .unwrap();
            assert_eq!(
                sim.state()
                    .intelligence()
                    .reports(OTHER)
                    .last()
                    .unwrap()
                    .kind,
                Gossip::Government(prior)
            );
            total += 1;
        }
        sim.execute(
            OWNER,
            Command::Progression(ProgressionOrder::SetPolicies {
                policies: cards.clone(),
            }),
        )
        .unwrap();
        let reported: Vec<_> = sim
            .state()
            .intelligence()
            .pending
            .iter()
            .filter_map(|v| match v.kind {
                Gossip::Policy(k) => Some(k),
                _ => None,
            })
            .collect();
        assert_eq!(reported, cards, "T{turn}");
        total += reported.len();
        if turn == 39 {
            assert_eq!(cards, [PolicyKind::Colonization, PolicyKind::Discipline]);
            assert_eq!(
                sim.state().players().get(OWNER).unwrap().active_policies,
                [PolicyKind::Discipline, PolicyKind::Colonization]
            );
        }
    }
    assert_eq!(total, 20);
}

#[test]
fn professional_army_can_be_enacted_again_in_the_only_wildcard() {
    let r = stock_rules();
    let mut s = fixture(92);
    let army = r
        .policies
        .iter()
        .find(|d| d.key == "professional_army")
        .unwrap();
    let serfdom = r.policies.iter().find(|d| d.key == "serfdom").unwrap();
    let republic = r
        .governments
        .iter()
        .find(|g| g.key == "classical_republic")
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(OWNER).unwrap();
    p.set_government(republic.kind);
    p.set_era(Era::Medieval);
    for card in [army, serfdom] {
        p.insert_civic(card.prereq_civic.unwrap());
    }
    let price = |s: &GameState| {
        economy::actions::base_upgrade_price(r, s, OWNER, UnitKind::Galley).unwrap()
    };
    let full = price(&s);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        OWNER,
        Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![serfdom.kind, army.kind],
        }),
    )
    .unwrap();
    let reduced = price(sim.state());
    assert!(reduced < full);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(95);
    w.player_mut(OWNER)
        .unwrap()
        .set_policy_unlocked_this_turn(true);
    let pos = PolicyPosition {
        slot: Wildcard,
        index: 0,
    };
    let card = PolicyPlacement {
        position: pos,
        policy: army.kind,
    };
    let edit = |clear| {
        Command::Progression(ProgressionOrder::EditPolicySlots {
            clear,
            add: vec![card],
        })
    };
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let before = sim.snapshot();
    assert!(sim.execute(OWNER, edit(vec![pos, pos])).is_err());
    assert!(sim.execute(OWNER, edit(vec![])).is_err());
    assert_eq!(sim.state(), &before);
    let report = sim.execute(OWNER, edit(vec![pos])).unwrap();
    let events: Vec<_> = report
        .events
        .into_iter()
        .filter_map(|e| match e {
            GameEvent::Government { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        events,
        [
            PolicyCleared(army.kind),
            PolicyEnacted(army.kind),
            PoliciesChanged
        ]
    );
    let p = sim.state().players().get(OWNER).unwrap();
    assert_eq!(p.policies_enacted(), 2);
    assert_eq!(price(sim.state()), reduced);
    let news = sim.state().intelligence().pending.last().unwrap();
    assert_eq!((news.turn, news.kind), (95, Gossip::Policy(army.kind)));
}

#[test]
fn explicit_clear_reactivates_a_restored_card_and_only_retracts_live_modifiers() {
    let r = stock_rules();
    let mut s = fixture(57);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(OWNER).unwrap();
    let ilkum = r.policies.iter().find(|c| c.key == "ilkum").unwrap();
    p.insert_civic(ilkum.prereq_civic.unwrap());
    p.insert_civic(c6_core::CivicKind::CodeOfLaws);
    let card = |slot, policy| PolicyPlacement {
        position: PolicyPosition { slot, index: 0 },
        policy,
    };
    let economic = card(c6_rules::PolicySlotKind::Economic, ilkum.kind);
    let military = card(c6_rules::PolicySlotKind::Military, PolicyKind::Discipline);
    p.restore_policy_slots(&[military, economic]);
    p.set_gold(100000);
    p.set_policy_unlocked_this_turn(false);
    let price = crate::progression::policy_unlock_cost(r, &s, OWNER);
    assert!(price > 0);
    let command = Command::Progression(ProgressionOrder::EditPolicySlots {
        clear: vec![economic.position, military.position],
        add: vec![economic, military],
    });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let result = sim.execute(OWNER, command.clone()).unwrap();
    let events: Vec<_> = result
        .events
        .into_iter()
        .filter_map(|e| match e {
            GameEvent::Government { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        events,
        [
            PolicyCleared(ilkum.kind),
            PolicyCleared(PolicyKind::Discipline),
            PolicyEnacted(ilkum.kind),
            PolicyEnacted(PolicyKind::Discipline),
            PoliciesChanged
        ]
    );
    let p = sim.state().players().get(OWNER).unwrap();
    assert!(p.has_policy_effects(ilkum.kind));
    assert_eq!(p.gold, 100000 - price);
    assert_eq!(p.unit_production_rounding_q8(UnitKind::Builder), 0);
    assert!(sim.execute(OWNER, command.clone()).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut context).set_turn(58);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(OWNER, command).unwrap();
    assert_eq!(
        sim.state()
            .players()
            .get(OWNER)
            .unwrap()
            .unit_production_rounding_q8(UnitKind::Builder),
        -1
    );
}
