use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::GameSpeed;
use c6_state::{
    ProductionItem, ProductionOrder,
    intelligence::{Contact, Gossip, Source},
};

use c6_state::delta::GovernmentEvent::{self, *};

fn government_events(events: &[c6_sim::GameEvent]) -> Vec<GovernmentEvent> {
    events
        .iter()
        .filter_map(|e| match e {
            c6_sim::GameEvent::Government { player, event } => {
                assert_eq!(*player, A);
                Some(*event)
            }
            _ => None,
        })
        .collect()
}

fn govern(government: GovernmentKind) -> Command {
    Command::Progression(ProgressionOrder::SetGovernment { government })
}
fn policies(cards: &[PolicyKind]) -> Command {
    Command::Progression(ProgressionOrder::SetPolicies {
        policies: cards.to_vec(),
    })
}

fn ready(w: &mut WorldMut<'_>, id: PlayerId, x: u32) -> CityId {
    let (_, i) = stock_rules();
    let city = found(w, id, x);
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item: ProductionItem::Unit(i.warrior),
            cost: 100000,
            progress: 0,
            fraction: 0,
        })
    });
    let mut p = w.player_mut(id).unwrap();
    p.set_current_tech(Some(i.rocketry));
    p.set_current_civic(Some(i.c_foreign_trade));
    city
}

#[test]
fn partial_government_loadout_requires_completion_only_when_feasible() {
    let i = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
    });
    assert_eq!(sim.obligations(A), [Obligation::ChoosePolicies]);
    sim.execute(A, policies(&[i.urban_planning])).unwrap();
    assert_eq!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ChoosePolicies))
    );
    let cmd = HeuristicPolicy::new().choose_command(
        &PlayerView::from_simulator(&sim, A).unwrap(),
        &mut c6_core::Rng::from_seed(1),
    );
    sim.execute(A, cmd).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().active_policies.len(),
        2
    );
    assert!(sim.validate(A, &policies(&[])).is_err());
    assert!(sim.validate(A, &Command::EndTurn).is_ok());
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.set_government(i.autocracy);
        p.insert_civic(i.c_code_of_laws);
    });
    sim.execute(A, policies(&[i.discipline])).unwrap();
    assert!(sim.validate(A, &Command::EndTurn).is_ok());
}

#[test]
fn paid_unlock_allows_one_government_change_and_reuses_compatible_cards() {
    let i = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.insert_civic(i.c_political_philosophy);
        p.set_gold(100000);
        *p.active_policies_mut() = vec![i.discipline, i.god_king];
    });
    let price = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .policy_unlock_cost();
    assert!(price > 0);
    assert!(sim.validate(A, &govern(i.autocracy)).is_err());
    sim.execute(A, Command::Progression(ProgressionOrder::UnlockPolicies))
        .unwrap();
    assert!(sim.validate(A, &govern(i.chiefdom)).is_err());
    assert!(
        sim.validate(A, &Command::Progression(ProgressionOrder::UnlockPolicies))
            .is_err()
    );
    let report = sim.execute(A, govern(i.autocracy)).unwrap();
    assert_eq!(
        government_events(&report.events),
        [
            PolicyCleared(i.discipline),
            PolicyCleared(i.god_king),
            GovernmentChanged(i.autocracy)
        ]
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, 100000 - price);
    assert_eq!(p.active_policies, [i.discipline, i.god_king]);
    assert!(sim.validate(A, &govern(i.oligarchy)).is_err());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .available_governments()
            .is_empty()
    );
}

#[test]
fn anarchy_ends_at_culture_after_three_turns_at_both_extreme_speeds() {
    let i = stock_rules().1;
    for speed in [GameSpeed::Online, GameSpeed::Marathon] {
        let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let home = ready(w, A, 2);
            ready(w, B, 19);
            w.add_city_building(home, i.shrine);
            w.set_met(A, B);
            w.edit_intelligence(|intel| {
                intel.record(
                    B,
                    A,
                    Contact {
                        since: 1,
                        level: 1,
                        source: Some(Source::Mission),
                        citizen: None,
                    },
                )
            });
            let mut p = w.player_mut(A).unwrap();
            p.insert_civic(i.c_code_of_laws);
            p.insert_civic(i.c_political_philosophy);
            p.set_government(i.autocracy);
            p.set_policy_unlocked_this_turn(true);
            *p.active_policies_mut() = vec![i.god_king, i.discipline];
            p.set_gold(50000);
            home
        });
        let start = sim.state().turn();
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .anarchy_turns(i.chiefdom),
            3
        );
        let report = sim.execute(A, govern(i.chiefdom)).unwrap();
        assert!(
            government_events(&report.events)
                .ends_with(&[AnarchyStarted, GovernmentChanged(GovernmentKind::NONE)])
        );
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.anarchy.as_ref().unwrap().ends, start + 3);
        assert_eq!(p.government, GovernmentKind::NONE);
        assert!(p.active_policies.is_empty());
        assert_eq!(
            PlayerView::from_simulator(&sim, A).unwrap().policy_slots(),
            [0; 4]
        );
        assert!(sim.validate(A, &govern(i.oligarchy)).is_err());
        assert!(sim.validate(A, &policies(&[i.god_king])).is_err());
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .gossip_reports()
                .iter()
                .any(|r| r.kind == Gossip::Anarchy(i.chiefdom))
        );
        let bytes = bincode::serialize(sim.state()).unwrap();
        let mut loaded = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
            .with_runtime_verification(true);
        for turn in 1..=3 {
            for id in [A, B] {
                let report = sim.execute(id, Command::EndTurn).unwrap();
                // Restoration during A's activation is private to A.
                assert!(government_events(&report.events).is_empty());
                loaded.execute(id, Command::EndTurn).unwrap();
                assert_eq!(sim.state(), loaded.state());
            }
            let p = sim.state().players().get(A).unwrap();
            assert_eq!(p.tech_progress[i.rocketry.index()], 0);
            assert!(p.gold < 50000);
            assert!(sim.state().cities().get(city).unwrap().queue[0].progress > 0);
            if turn < 3 {
                assert!(p.anarchy.is_some());
                assert_eq!(p.faith, 0);
                assert_eq!(p.civic_progress[i.c_foreign_trade.index()], 0);
            } else {
                assert!(p.anarchy.is_none());
                assert_eq!(p.government, i.chiefdom);
                assert!(p.faith > 0);
                assert!(p.civic_progress[i.c_foreign_trade.index()] > 0);
                assert_eq!(p.active_policies, [i.discipline]);
                assert!(p.policy_unlocked_this_turn);
                assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
                assert!(sim.validate(A, &govern(i.autocracy)).is_err());
            }
        }
    }
}

#[test]
fn a_new_policy_slot_reopens_the_loadout_and_preserves_existing_cards() {
    let (r, i) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        let turn = w.state().turn();
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.set_last_policy_change(Some(turn));
        *p.active_policies_mut() = vec![i.discipline, i.god_king];
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "forbidden_city")
            .unwrap()
            .kind;
        let runtime = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &runtime,
            city,
            ProductionItem::Wonder {
                kind,
                plot: plot(3),
            },
        );
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.policy_slots(), [1, 1, 0, 1]);
    assert_eq!(view.player().last_policy_change, None);
    assert_eq!(view.player().active_policies, [i.discipline, i.god_king]);
    assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
    assert!(
        sim.validate(A, &policies(&[i.discipline, i.god_king, i.urban_planning]))
            .is_ok()
    );
}

use c6_rules::PolicySlotKind::{Diplomatic, Economic, GreatPerson, Military, Wildcard};
use c6_state::{PolicyPlacement, PolicyPosition};

fn placed(slot: PolicySlotKind, index: u8, policy: PolicyKind) -> PolicyPlacement {
    PolicyPlacement {
        position: PolicyPosition { slot, index },
        policy,
    }
}
fn arrange(placements: Vec<PolicyPlacement>) -> Command {
    Command::Progression(ProgressionOrder::SetPolicySlots { placements })
}

#[test]
fn the_same_card_survives_removing_military_slots_only_when_assigned_to_wildcard() {
    let i = stock_rules().1;
    for slot in [Military, Wildcard] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            ready(w, A, 2);
            ready(w, B, 19);
            let mut p = w.player_mut(A).unwrap();
            p.set_government(i.autocracy);
            p.insert_civic(i.c_code_of_laws);
            p.insert_civic(i.c_political_philosophy);
            p.set_policy_unlocked_this_turn(true);
        });
        sim.execute(A, arrange(vec![placed(slot, 0, i.discipline)]))
            .unwrap();
        let save = serde_json::to_vec(sim.state()).unwrap();
        let mut sim = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap())
            .with_runtime_verification(true);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .policy_placements(),
            [placed(slot, 0, i.discipline)]
        );
        sim.execute(A, govern(i.classical_republic)).unwrap();
        assert_eq!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .has_policy(i.discipline),
            slot == Wildcard
        );
    }
}

#[test]
fn slot_swaps_validate_the_complete_assignment_before_charging_or_replacing_cards() {
    let (r, i) = stock_rules();
    let leader = r
        .policies
        .iter()
        .find(|d| d.key == "charismatic_leader")
        .unwrap()
        .kind;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.set_government(i.autocracy);
        p.insert_civic(i.c_code_of_laws);
        p.insert_civic(i.c_political_philosophy);
        p.set_gold(1000000);
        *p.active_policies_mut() = vec![i.discipline, i.god_king, leader, i.urban_planning];
    });
    let price = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .policy_unlock_cost();
    assert!(price > 0);
    let before = sim.snapshot();
    for invalid in [
        vec![
            placed(Military, 0, i.discipline),
            placed(Wildcard, 0, i.discipline),
        ],
        vec![
            placed(Economic, 0, i.god_king),
            placed(Economic, 0, i.urban_planning),
        ],
        vec![placed(Wildcard, 1, i.discipline)],
        vec![placed(GreatPerson, 0, i.discipline)],
        vec![placed(Diplomatic, 0, i.discipline)],
        vec![placed(Military, 0, PolicyKind::NONE)],
    ] {
        assert!(sim.execute(A, arrange(invalid)).is_err());
        assert_eq!(sim.state(), &before);
    }
    let cards = vec![
        placed(Military, 0, i.discipline),
        placed(Economic, 0, i.urban_planning),
        placed(Diplomatic, 0, leader),
        placed(Wildcard, 0, i.god_king),
    ];
    let cmd = arrange(cards.clone());
    let wire = bincode::serialize(&cmd).unwrap();
    sim.execute(A, bincode::deserialize(&wire).unwrap())
        .unwrap();
    let mut reversed = cards.clone();
    reversed.reverse();
    sim.execute(A, arrange(reversed)).unwrap();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.policy_placements(), cards);
    assert_eq!(v.player().gold, 1000000 - price);
    assert!(
        sim.validate(
            A,
            &policies(&[i.discipline, i.god_king, leader, i.urban_planning])
        )
        .is_err()
    );
}

#[test]
fn review_a_civic_government_unlock_without_adopting_it() {
    let (r, i) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.set_current_civic(Some(i.c_political_philosophy));
        assert_eq!(
            c6_sim::progression::credit_culture(r, w, A, 1000000),
            Some(i.c_political_philosophy)
        );
        w.player_mut(A)
            .unwrap()
            .set_current_civic(Some(i.c_foreign_trade));
    });
    assert_eq!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(
            Obligation::ConsiderGovernment
        ))
    );
    let acknowledge = Command::Progression(ProgressionOrder::ConsiderGovernment);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        HeuristicPolicy::new().choose_command(&view, &mut c6_core::Rng::from_seed(17)),
        acknowledge
    );
    sim.execute(A, acknowledge.clone()).unwrap();
    assert!(sim.validate(A, &acknowledge).is_err());
    assert_eq!(sim.state().players().get(A).unwrap().government, i.chiefdom);
    sim.execute(A, govern(i.oligarchy)).unwrap();
}

#[test]
fn delayed_plaza_building_unlocks_the_last_government_of_its_tier() {
    let (r, i) = stock_rules();
    let higher = r.governments.iter().find(|g| g.tier == 2).unwrap();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_political_philosophy);
        p.insert_civic(higher.prereq_civic.unwrap());
        p.set_government(i.oligarchy);
        p.set_policy_unlocked_this_turn(true);
        home
    });
    sim.execute(A, govern(higher.kind)).unwrap();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut p = w.player_mut(A).unwrap();
    p.set_policy_unlocked_this_turn(false);
    p.set_last_policy_change(Some(1));
    let rt = SimRuntime::rebuild(w.state());
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    economy::complete_item(r, &mut w, &rt, city, ProductionItem::Building(hall));
    let sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.available_policies().contains(&i.oligarchic_legacy));
    assert!(view.player().policy_unlocked_this_turn);
    assert!(view.player().last_policy_change.is_none());
    assert!(
        !view
            .player()
            .government_legacies
            .contains(higher.kind.index())
    );
}

#[test]
fn exhausted_great_person_class_releases_exactly_its_own_slot_during_culture() {
    let (r, i) = stock_rules();
    let inspiration = r.policies.iter().find(|d| d.key == "inspiration").unwrap();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        c6_sim::progression::great_people::initialize(r, w);
        let mut p = w.player_mut(A).unwrap();
        let gov = r
            .governments
            .iter()
            .find(|g| g.wildcard_slots >= 2)
            .unwrap();
        p.set_government(gov.kind);
        p.insert_civic(inspiration.prereq_civic.unwrap());
        p.insert_civic(i.c_code_of_laws);
    });
    let later = placed(Wildcard, 1, i.discipline);
    sim.execute(
        A,
        arrange(vec![placed(Wildcard, 0, inspiration.kind), later]),
    )
    .unwrap();
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new())
        .edit_great_people(|g| g.current[c6_rules::GreatPersonClass::Scientist as usize] = None);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .available_policies()
            .contains(&inspiration.kind)
    );
    for id in [A, B] {
        sim.execute(id, Command::EndTurn).unwrap();
    }
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .policy_placements(),
        [later]
    );
}

#[test]
fn builder_production_retracts_only_changed_slots_and_accumulates_across_reuse() {
    let (r, i) = stock_rules();
    let card = r.policies.iter().find(|d| d.key == "ilkum").unwrap();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.insert_civic(card.prereq_civic.unwrap());
        p.set_government(i.autocracy);
        p.set_gold(1_000_000);
    });
    for (cards, ticks) in [
        (vec![i.discipline, card.kind], 0),
        (vec![card.kind], 0),
        (vec![i.discipline, i.urban_planning], -1),
        (vec![i.discipline, card.kind], -1),
        (vec![i.discipline, i.god_king], -2),
    ] {
        let report = sim.execute(A, policies(&cards)).unwrap();
        let events = government_events(&report.events);
        assert_eq!(events.last(), Some(&PoliciesChanged));
        if cards == [card.kind] {
            assert_eq!(events, [PolicyCleared(i.discipline), PoliciesChanged]);
        }
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.unit_production_rounding_q8(i.builder), ticks);
        assert_eq!(p.unit_production_rounding_q8(i.settler), 0);
    }
}

#[test]
fn integrated_space_cell_retraction_follows_occupied_slots_and_existing_sites() {
    let (r, i) = stock_rules();
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "integrated_space_cell")
        .unwrap();
    let port = r
        .buildings
        .iter()
        .find(|d| d.key == "seaport")
        .unwrap()
        .kind;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        w.add_city_building(city, port);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.insert_civic(card.prereq_civic.unwrap());
        p.set_government(i.autocracy);
        p.set_gold(1_000_000);
        city
    });
    for (cards, ticks) in [
        (vec![card.kind], 0),
        (vec![card.kind, i.urban_planning], 0),
        (vec![i.discipline], -1),
        (vec![card.kind], -1),
        (vec![i.discipline], -2),
    ] {
        sim.execute(A, policies(&cards)).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            (c.project_rounding.space, c.project_rounding.all),
            (ticks, 0)
        );
    }
}

#[test]
fn restored_slots_only_reattach_effects_when_enacted_again() {
    let (r, i) = stock_rules();
    let ilkum = r.policies.iter().find(|d| d.key == "ilkum").unwrap();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        for civic in [
            i.c_code_of_laws,
            i.c_political_philosophy,
            ilkum.prereq_civic.unwrap(),
        ] {
            p.insert_civic(civic);
        }
        p.set_policy_unlocked_this_turn(true);
        p.enact_policy(ilkum.kind);
        p.active_policies_mut().push(ilkum.kind);
        city
    });
    sim.execute(A, govern(i.autocracy)).unwrap();
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let p = sim.state().players().get(A).unwrap();
    assert!(p.has_policy(ilkum.kind) && p.has_enacted_policy(ilkum.kind));
    assert!(!p.has_policy_effects(ilkum.kind));
    assert_eq!(p.unit_production_rounding_q8(i.builder), -1);
    let before = economy::city_yields(r, sim.state(), city).production;
    sim.execute(A, policies(&[ilkum.kind, i.discipline]))
        .unwrap();
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_policy_effects(ilkum.kind)
    );
    let result = sim
        .execute(
            A,
            arrange(vec![
                placed(Economic, 0, i.urban_planning),
                placed(Wildcard, 0, ilkum.kind),
            ]),
        )
        .unwrap();
    let p = sim.state().players().get(A).unwrap();
    assert!(p.has_policy_effects(ilkum.kind));
    assert!(government_events(&result.events).contains(&PolicyEnacted(ilkum.kind)));
    assert_eq!(p.unit_production_rounding_q8(i.builder), -1);
    assert_eq!(
        economy::city_yields(r, sim.state(), city).production,
        before + 100
    );
}
