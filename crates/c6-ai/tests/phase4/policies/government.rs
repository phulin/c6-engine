use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{CivicKind, TechKind, UnitKind};
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::GameSpeed;
use c6_sim::state::{
    ProductionItem, ProductionOrder,
    intelligence::{Contact, Gossip, Source},
};

use c6_sim::state::reports::GovernmentEvent::{self, *};

fn government_events(events: &[c6_sim::Notice]) -> Vec<GovernmentEvent> {
    events
        .iter()
        .filter_map(|e| match e {
            c6_sim::Notice::Government { event } => Some(*event),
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
    let city = found(w, id, x);
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Warrior),
            cost: 100000,
            progress: 0,
            fraction: 0,
        })
    });
    let p = w.player_mut(id).unwrap();
    p.set_current_tech(Some(TechKind::Rocketry));
    p.set_current_civic(Some(CivicKind::ForeignTrade));
    city
}

#[test]
fn partial_government_loadout_requires_completion_only_when_feasible() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::CodeOfLaws.index());
    });
    assert_eq!(sim.obligations(A), [Obligation::ChoosePolicies]);
    sim.execute(A, policies(&[PolicyKind::UrbanPlanning]))
        .unwrap();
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
        let p = w.player_mut(A).unwrap();
        p.set_government(GovernmentKind::Autocracy);
        p.civics.insert(CivicKind::CodeOfLaws.index());
    });
    sim.execute(A, policies(&[PolicyKind::Discipline])).unwrap();
    assert!(sim.validate(A, &Command::EndTurn).is_ok());
}

#[test]
fn paid_unlock_allows_one_government_change_and_reuses_compatible_cards() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::CodeOfLaws.index());
        p.civics.insert(CivicKind::PoliticalPhilosophy.index());
        p.set_gold(100000);
        *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::GodKing];
    });
    let price = c6_sim::progression::policy_unlock_cost(sim.rules(), sim.state(), A);
    assert!(price > 0);
    assert!(sim.validate(A, &govern(GovernmentKind::Autocracy)).is_err());
    sim.execute(A, Command::Progression(ProgressionOrder::UnlockPolicies))
        .unwrap();
    assert!(sim.validate(A, &govern(GovernmentKind::Chiefdom)).is_err());
    assert!(
        sim.validate(A, &Command::Progression(ProgressionOrder::UnlockPolicies))
            .is_err()
    );
    let report = sim
        .execute_with_notices(A, govern(GovernmentKind::Autocracy))
        .unwrap();
    assert_eq!(
        government_events(&report),
        [
            PolicyCleared(PolicyKind::Discipline),
            PolicyCleared(PolicyKind::GodKing),
            GovernmentChanged(GovernmentKind::Autocracy)
        ]
    );
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, 100000 - price);
    assert_eq!(
        p.active_policies,
        [PolicyKind::Discipline, PolicyKind::GodKing]
    );
    assert!(sim.validate(A, &govern(GovernmentKind::Oligarchy)).is_err());
    assert!(
        sim.rules()
            .governments
            .iter()
            .filter(|g| {
                c6_sim::progression::can_adopt_government(sim.rules(), sim.state(), A, g.kind)
                    .is_ok()
            })
            .next()
            .is_none()
    );
}

#[test]
fn anarchy_ends_at_culture_after_three_turns_at_both_extreme_speeds() {
    for speed in [GameSpeed::Online, GameSpeed::Marathon] {
        let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let home = ready(w, A, 2);
            ready(w, B, 19);
            w.add_city_building(home, c6_core::BuildingKind::Shrine);
            w.set_met(A, B);
            w.intelligence_mut().record(
                B,
                A,
                Contact {
                    since: 1,
                    level: 1,
                    source: Some(Source::Mission),
                    citizen: None,
                },
            );
            let p = w.player_mut(A).unwrap();
            p.civics.insert(CivicKind::CodeOfLaws.index());
            p.civics.insert(CivicKind::PoliticalPhilosophy.index());
            p.set_government(GovernmentKind::Autocracy);
            p.policy_unlocked_this_turn = true;
            *p.active_policies_mut() = vec![PolicyKind::GodKing, PolicyKind::Discipline];
            p.set_gold(50000);
            home
        });
        let start = sim.state().turn();
        assert_eq!(
            c6_sim::progression::government::anarchy_turns(
                PlayerView::from_simulator(&sim, A).unwrap().player(),
                GovernmentKind::Chiefdom
            ),
            3
        );
        let report = sim
            .execute_with_notices(A, govern(GovernmentKind::Chiefdom))
            .unwrap();
        assert!(
            government_events(&report)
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
        assert!(sim.validate(A, &govern(GovernmentKind::Oligarchy)).is_err());
        assert!(sim.validate(A, &policies(&[PolicyKind::GodKing])).is_err());
        assert!(
            sim.state()
                .intelligence()
                .reports(B)
                .iter()
                .any(|r| r.kind == Gossip::Anarchy(GovernmentKind::Chiefdom))
        );
        let bytes = bincode::serialize(sim.state()).unwrap();
        let mut loaded = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
        for turn in 1..=3 {
            for id in [A, B] {
                let report = sim.execute_with_notices(id, Command::EndTurn).unwrap();
                // Restoration during A's activation is private to A.
                assert!(government_events(&report).is_empty());
                loaded.execute(id, Command::EndTurn).unwrap();
                assert_eq!(sim.state(), loaded.state());
            }
            let p = sim.state().players().get(A).unwrap();
            assert_eq!(p.tech_progress[TechKind::Rocketry.index()], 0);
            assert!(p.gold < 50000);
            assert!(sim.state().cities().get(city).unwrap().queue[0].progress > 0);
            if turn < 3 {
                assert!(p.anarchy.is_some());
                assert_eq!(p.faith, 0);
                assert_eq!(p.civic_progress[CivicKind::ForeignTrade.index()], 0);
            } else {
                assert!(p.anarchy.is_none());
                assert_eq!(p.government, GovernmentKind::Chiefdom);
                assert!(p.faith > 0);
                assert!(p.civic_progress[CivicKind::ForeignTrade.index()] > 0);
                assert_eq!(p.active_policies, [PolicyKind::Discipline]);
                assert!(p.policy_unlocked_this_turn);
                assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
                assert!(sim.validate(A, &govern(GovernmentKind::Autocracy)).is_err());
            }
        }
    }
}

#[test]
fn a_new_policy_slot_reopens_the_loadout_and_preserves_existing_cards() {
    let r = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        let turn = w.state().turn();
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::CodeOfLaws.index());
        p.last_policy_change = Some(turn);
        *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::GodKing];
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "forbidden_city")
            .unwrap()
            .kind;
        economy::complete_item(
            w,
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
    assert_eq!(
        view.player().active_policies,
        [PolicyKind::Discipline, PolicyKind::GodKing]
    );
    assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
    assert!(
        sim.validate(
            A,
            &policies(&[
                PolicyKind::Discipline,
                PolicyKind::GodKing,
                PolicyKind::UrbanPlanning
            ])
        )
        .is_ok()
    );
}

use c6_rules::PolicySlotKind::{Diplomatic, Economic, GreatPerson, Military, Wildcard};
use c6_sim::state::{PolicyPlacement, PolicyPosition};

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
    for slot in [Military, Wildcard] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            ready(w, A, 2);
            ready(w, B, 19);
            let p = w.player_mut(A).unwrap();
            p.set_government(GovernmentKind::Autocracy);
            p.civics.insert(CivicKind::CodeOfLaws.index());
            p.civics.insert(CivicKind::PoliticalPhilosophy.index());
            p.policy_unlocked_this_turn = true;
        });
        sim.execute(A, arrange(vec![placed(slot, 0, PolicyKind::Discipline)]))
            .unwrap();
        let save = serde_json::to_vec(sim.state()).unwrap();
        let mut sim = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap());
        assert_eq!(
            c6_sim::progression::government::placements(
                sim.rules(),
                sim.state(),
                PlayerView::from_simulator(&sim, A).unwrap().player()
            ),
            [placed(slot, 0, PolicyKind::Discipline)]
        );
        sim.execute(A, govern(GovernmentKind::ClassicalRepublic))
            .unwrap();
        assert_eq!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .has_policy(PolicyKind::Discipline),
            slot == Wildcard
        );
    }
}

#[test]
fn slot_swaps_validate_the_complete_assignment_before_charging_or_replacing_cards() {
    let r = stock_rules();
    let leader = r
        .policies
        .iter()
        .find(|d| d.key == "charismatic_leader")
        .unwrap()
        .kind;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.set_government(GovernmentKind::Autocracy);
        p.civics.insert(CivicKind::CodeOfLaws.index());
        p.civics.insert(CivicKind::PoliticalPhilosophy.index());
        p.set_gold(1000000);
        *p.active_policies_mut() = vec![
            PolicyKind::Discipline,
            PolicyKind::GodKing,
            leader,
            PolicyKind::UrbanPlanning,
        ];
    });
    let price = c6_sim::progression::policy_unlock_cost(sim.rules(), sim.state(), A);
    assert!(price > 0);
    let before = sim.snapshot();
    for invalid in [
        vec![
            placed(Military, 0, PolicyKind::Discipline),
            placed(Wildcard, 0, PolicyKind::Discipline),
        ],
        vec![
            placed(Economic, 0, PolicyKind::GodKing),
            placed(Economic, 0, PolicyKind::UrbanPlanning),
        ],
        vec![placed(Wildcard, 1, PolicyKind::Discipline)],
        vec![placed(GreatPerson, 0, PolicyKind::Discipline)],
        vec![placed(Diplomatic, 0, PolicyKind::Discipline)],
        vec![placed(Military, 0, PolicyKind::NONE)],
    ] {
        assert!(sim.execute(A, arrange(invalid)).is_err());
        assert_eq!(sim.state(), &before);
    }
    let cards = vec![
        placed(Military, 0, PolicyKind::Discipline),
        placed(Economic, 0, PolicyKind::UrbanPlanning),
        placed(Diplomatic, 0, leader),
        placed(Wildcard, 0, PolicyKind::GodKing),
    ];
    let cmd = arrange(cards.clone());
    let wire = bincode::serialize(&cmd).unwrap();
    sim.execute(A, bincode::deserialize(&wire).unwrap())
        .unwrap();
    let mut reversed = cards.clone();
    reversed.reverse();
    sim.execute(A, arrange(reversed)).unwrap();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        c6_sim::progression::government::placements(sim.rules(), sim.state(), v.player()),
        cards
    );
    assert_eq!(v.player().gold, 1000000 - price);
    assert!(
        sim.validate(
            A,
            &policies(&[
                PolicyKind::Discipline,
                PolicyKind::GodKing,
                leader,
                PolicyKind::UrbanPlanning
            ])
        )
        .is_err()
    );
}

#[test]
fn review_a_civic_government_unlock_without_adopting_it() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.set_current_civic(Some(CivicKind::PoliticalPhilosophy));
        assert_eq!(
            c6_sim::progression::credit_culture(w, A, 1000000),
            Some(CivicKind::PoliticalPhilosophy)
        );
        w.player_mut(A)
            .unwrap()
            .set_current_civic(Some(CivicKind::ForeignTrade));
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
    assert_eq!(
        sim.state().players().get(A).unwrap().government,
        GovernmentKind::Chiefdom
    );
    sim.execute(A, govern(GovernmentKind::Oligarchy)).unwrap();
}

#[test]
fn delayed_plaza_building_unlocks_the_last_government_of_its_tier() {
    let r = stock_rules();
    let higher = r.governments.iter().find(|g| g.tier == 2).unwrap();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::PoliticalPhilosophy.index());
        p.civics.insert(higher.prereq_civic.unwrap().index());
        p.set_government(GovernmentKind::Oligarchy);
        p.policy_unlocked_this_turn = true;
        home
    });
    sim.execute(A, govern(higher.kind)).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = w.player_mut(A).unwrap();
    p.policy_unlocked_this_turn = false;
    p.last_policy_change = Some(1);
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    economy::complete_item(&mut w, city, ProductionItem::Building(hall));
    let sim = Simulator::from_snapshot(s);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.available_policies()
            .contains(&PolicyKind::OligarchicLegacy)
    );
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
    let r = stock_rules();
    let inspiration = r.policies.iter().find(|d| d.key == "inspiration").unwrap();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        c6_sim::progression::great_people::initialize(w);
        let p = w.player_mut(A).unwrap();
        let gov = r
            .governments
            .iter()
            .find(|g| g.wildcard_slots >= 2)
            .unwrap();
        p.set_government(gov.kind);
        p.civics.insert(inspiration.prereq_civic.unwrap().index());
        p.civics.insert(CivicKind::CodeOfLaws.index());
    });
    let later = placed(Wildcard, 1, PolicyKind::Discipline);
    sim.execute(
        A,
        arrange(vec![placed(Wildcard, 0, inspiration.kind), later]),
    )
    .unwrap();
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .great_people_mut()
        .current[c6_rules::GreatPersonClass::Scientist as usize] = None;
    let mut sim = Simulator::from_snapshot(s);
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
        c6_sim::progression::government::placements(
            sim.rules(),
            sim.state(),
            PlayerView::from_simulator(&sim, A).unwrap().player()
        ),
        [later]
    );
}

#[test]
fn builder_production_retracts_only_changed_slots_and_accumulates_across_reuse() {
    let r = stock_rules();
    let card = r.policies.iter().find(|d| d.key == "ilkum").unwrap();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::CodeOfLaws.index());
        p.civics.insert(card.prereq_civic.unwrap().index());
        p.set_government(GovernmentKind::Autocracy);
        p.set_gold(1_000_000);
    });
    for (cards, ticks) in [
        (vec![PolicyKind::Discipline, card.kind], 0),
        (vec![card.kind], 0),
        (vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning], -1),
        (vec![PolicyKind::Discipline, card.kind], -1),
        (vec![PolicyKind::Discipline, PolicyKind::GodKing], -2),
    ] {
        let report = sim.execute_with_notices(A, policies(&cards)).unwrap();
        let events = government_events(&report);
        assert_eq!(events.last(), Some(&PoliciesChanged));
        if cards == [card.kind] {
            assert_eq!(
                events,
                [PolicyCleared(PolicyKind::Discipline), PoliciesChanged]
            );
        }
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.unit_production_rounding_q8(UnitKind::Builder), ticks);
        assert_eq!(p.unit_production_rounding_q8(UnitKind::Settler), 0);
    }
}

#[test]
fn integrated_space_cell_retraction_follows_occupied_slots_and_existing_sites() {
    let r = stock_rules();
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
        let p = w.player_mut(A).unwrap();
        p.civics.insert(CivicKind::CodeOfLaws.index());
        p.civics.insert(card.prereq_civic.unwrap().index());
        p.set_government(GovernmentKind::Autocracy);
        p.set_gold(1_000_000);
        city
    });
    for (cards, ticks) in [
        (vec![card.kind], 0),
        (vec![card.kind, PolicyKind::UrbanPlanning], 0),
        (vec![PolicyKind::Discipline], -1),
        (vec![card.kind], -1),
        (vec![PolicyKind::Discipline], -2),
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
    let r = stock_rules();
    let ilkum = r.policies.iter().find(|d| d.key == "ilkum").unwrap();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        let p = w.player_mut(A).unwrap();
        for civic in [
            CivicKind::CodeOfLaws,
            CivicKind::PoliticalPhilosophy,
            ilkum.prereq_civic.unwrap(),
        ] {
            p.civics.insert(civic.index());
        }
        p.policy_unlocked_this_turn = true;
        p.enact_policy(ilkum.kind);
        p.active_policies_mut().push(ilkum.kind);
        city
    });
    sim.execute(A, govern(GovernmentKind::Autocracy)).unwrap();
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
    );
    let p = sim.state().players().get(A).unwrap();
    assert!(p.has_policy(ilkum.kind) && p.has_enacted_policy(ilkum.kind));
    assert!(!p.has_policy_effects(ilkum.kind));
    assert_eq!(p.unit_production_rounding_q8(UnitKind::Builder), -1);
    let before = economy::city_yields(r, sim.state(), city).production;
    sim.execute(A, policies(&[ilkum.kind, PolicyKind::Discipline]))
        .unwrap();
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_policy_effects(ilkum.kind)
    );
    let result = sim
        .execute_with_notices(
            A,
            arrange(vec![
                placed(Economic, 0, PolicyKind::UrbanPlanning),
                placed(Wildcard, 0, ilkum.kind),
            ]),
        )
        .unwrap();
    let p = sim.state().players().get(A).unwrap();
    assert!(p.has_policy_effects(ilkum.kind));
    assert!(government_events(&result).contains(&PolicyEnacted(ilkum.kind)));
    assert_eq!(p.unit_production_rounding_q8(UnitKind::Builder), -1);
    assert_eq!(
        economy::city_yields(r, sim.state(), city).production,
        before + 100
    );
}
