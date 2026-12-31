//! Research boundaries on the README match, without a major-player driver.
use super::*;
use crate::{Simulator, diplomacy::congress};
use c6_core::{CivicKind, TechKind};
use c6_rules::{Age, CityState, Era, Leader, stock_rules};

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);

fn duel() -> GameState {
    let s = Simulator::new_stock(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
    .snapshot();
    let minors: Vec<_> = s
        .players()
        .iter()
        .filter_map(|(_, p)| p.city_state)
        .collect();
    assert_eq!(minors, [CityState::Ayutthaya, CityState::Zanzibar]);
    s
}

#[test]
fn instant_rewards_leave_opening_overflow_alone_until_an_overshoot() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let baseline = w.state().players().get(ROME).unwrap().lifetime_culture;
    w.set_science_overflow(ROME, 117);
    w.set_culture_overflow(ROME, 119);
    w.set_current_tech(ROME, Some(TechKind::Mining));
    w.set_current_civic(ROME, Some(CivicKind::CodeOfLaws));
    assert_eq!(instant_science(&mut w, ROME, 2400), None);
    assert_eq!(instant_culture(&mut w, ROME, 1900), None);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!((p.science_overflow, p.culture_overflow), (117, 119));
    assert_eq!(p.lifetime_culture, baseline + 1900);
    assert_eq!(instant_science(&mut w, ROME, 103), Some(TechKind::Mining));
    assert_eq!(
        instant_culture(&mut w, ROME, 105),
        Some(CivicKind::CodeOfLaws)
    );
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!((p.science_overflow, p.culture_overflow), (3, 5));
    assert_eq!(p.lifetime_culture, baseline + 2000);
    assert_eq!(p.tech_progress[TechKind::Mining.index()], 0);
    assert_eq!(p.civic_progress[CivicKind::CodeOfLaws.index()], 0);
    w.set_current_tech(ROME, Some(TechKind::Pottery));
    w.set_current_civic(ROME, Some(CivicKind::ForeignTrade));
    credit_science(&mut w, ROME, 0);
    credit_culture(&mut w, ROME, 0);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!((p.science_overflow, p.culture_overflow), (0, 0));
    assert_eq!(p.tech_progress[TechKind::Pottery.index()], 3);
    assert_eq!(p.civic_progress[CivicKind::ForeignTrade.index()], 5);
    assert_eq!(p.lifetime_culture, baseline + 2005);
}

#[test]
fn qins_construction_inspiration_can_finish_a_second_tree_without_spending_overflow() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let civic = CivicKind::GamesAndRecreation;
    for actor in [QIN, ROME] {
        let baseline = w.state().players().get(actor).unwrap().lifetime_culture;
        w.set_techs(actor, r.tech(TechKind::Construction).prereqs);
        w.set_civics(actor, r.civic(civic).prereqs);
        w.set_current_civic(actor, Some(civic));
        w.set_current_tech(actor, Some(TechKind::Construction));
        w.set_culture_overflow(actor, 133);
        w.set_science_overflow(actor, 211);
        assert!(can_research_tech(w.state(), actor, TechKind::Construction));
        assert!(can_research_civic(w.state(), actor, civic));
        instant_culture(&mut w, actor, 6803);
        grant_technology(&mut w, actor, TechKind::Construction);
        let p = w.state().players().get(actor).unwrap();
        assert_eq!((p.science_overflow, p.culture_overflow), (211, 133));
        assert!(p.civic_boosts.contains(civic.index()));
        // Classical costs 132 in Ancient. Rome earns 51 and Qin 64.
        assert_eq!(p.has_civic(civic), actor == QIN);
        assert_eq!(
            p.civic_progress[civic.index()],
            if actor == QIN { 0 } else { 11903 }
        );
        assert_eq!(
            p.lifetime_culture - baseline,
            if actor == QIN { 13200 } else { 11903 }
        );
        assert_eq!(p.current_civic, (actor == ROME).then_some(civic));
        assert!(!boost_civic(&mut w, actor, civic));
    }
}

#[test]
fn a_late_discovery_waits_for_activation_then_starts_the_medieval_countdown() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(41);
    ages::advance(&mut w, Era::Classical);
    let feudalism = r
        .boosts
        .as_ref()
        .unwrap()
        .civic
        .iter()
        .find(|(_, t)| *t == TechKind::Stirrups)
        .unwrap()
        .0;
    w.grant_civic(QIN, CivicKind::DefensiveTactics);
    let score = w.state().players().get(QIN).unwrap().ages.era_score;
    w.set_turn(70);
    assert!(can_research_civic(w.state(), QIN, feudalism));
    grant_civic(&mut w, QIN, feudalism);
    let p = w.state().players().get(QIN).unwrap();
    assert!(p.tech_boosts.contains(TechKind::Stirrups.index()));
    assert_eq!(p.ages.era_score, score + 2);
    assert!(p.era < Era::Medieval);
    w.set_turn(71);
    ages::begin_round(&mut w);
    assert_eq!(w.state().era_transition_turn(), None);
    activate_era(&mut w, QIN);
    assert_eq!(w.state().players().get(QIN).unwrap().era, Era::Medieval);
    w.set_turn(72);
    ages::begin_round(&mut w);
    assert_eq!(w.state().era_transition_turn(), Some(82));
    let golden = ages::thresholds(w.state().players().get(QIN).unwrap()).1;
    w.set_era_score(QIN, golden);
    w.set_turn(81);
    assert!(ages::begin_round(&mut w).is_empty());
    congress::advance(&mut w);
    w.set_turn(82);
    assert!(ages::begin_round(&mut w).contains(&(QIN, Age::Heroic)));
    congress::advance(&mut w);

    assert_eq!(w.state().congress().next_session, 112);
}

#[test]
fn era_discount_settles_existing_progress_even_with_no_income() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_current_tech(ROME, Some(TechKind::Pottery));
    w.set_current_civic(ROME, Some(CivicKind::CodeOfLaws));
    w.set_science_overflow(ROME, 0);
    w.set_culture_overflow(ROME, 0);
    assert!(!can_research_tech(w.state(), ROME, TechKind::Writing));
    assert!(!can_research_civic(
        w.state(),
        ROME,
        CivicKind::ForeignTrade
    ));
    credit_science(&mut w, ROME, 2103);
    credit_culture(&mut w, ROME, 1705);
    let before = w.state().players().get(ROME).unwrap().lifetime_culture;
    w.set_world_era(Era::Classical);
    assert_eq!(credit_science(&mut w, ROME, 0), Some(TechKind::Pottery));
    assert_eq!(credit_culture(&mut w, ROME, 0), Some(CivicKind::CodeOfLaws));
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!((p.science_overflow, p.culture_overflow), (103, 105));
    assert_eq!(p.lifetime_culture, before);
    assert!(can_research_tech(w.state(), ROME, TechKind::Writing));
    assert!(can_research_civic(w.state(), ROME, CivicKind::ForeignTrade));
}

#[test]
fn opening_uses_the_higher_of_both_trees_and_does_not_repeat_a_completed_grant() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let civic = CivicKind::MedievalFaires;
    let titles = w.state().players().get(QIN).unwrap().governor_titles;
    w.set_techs(QIN, r.tech(TechKind::IronWorking).prereqs);
    w.set_current_tech(QIN, Some(TechKind::IronWorking));
    w.set_science_overflow(QIN, 14407);
    w.set_civics(QIN, r.civic(civic).prereqs);
    grant_civic(&mut w, QIN, civic);
    grant_civic(&mut w, QIN, civic);
    assert_eq!(w.state().players().get(QIN).unwrap().era, Era::Ancient);
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(ROME, crate::Command::EndTurn).unwrap();
    assert!(
        sim.state()
            .players()
            .get(QIN)
            .unwrap()
            .has_tech(TechKind::IronWorking)
    );
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.governor_titles, titles + 1);
    assert_eq!(p.era, Era::Medieval);
    assert_eq!(p.science_overflow, 7);
}

#[path = "civvis_policy.rs"]
mod civvis_policy;

#[path = "duel_government.rs"]
mod government_lifecycle;

#[test]
fn research_queues_keep_banked_income_and_skip_completed_tail_entries() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_tech_queue(
        ROME,
        &[TechKind::Mining, TechKind::Pottery, TechKind::Writing],
    );
    w.set_civic_queue(
        ROME,
        &[
            CivicKind::CodeOfLaws,
            CivicKind::ForeignTrade,
            CivicKind::Craftsmanship,
        ],
    );
    grant_technology(&mut w, ROME, TechKind::Pottery);
    grant_civic(&mut w, ROME, CivicKind::ForeignTrade);
    let p = w.state().players().get(ROME).unwrap();
    assert!(
        p.tech_queue()
            .eq([TechKind::Mining, TechKind::Pottery, TechKind::Writing])
    );
    assert!(p.civic_queue().eq([
        CivicKind::CodeOfLaws,
        CivicKind::ForeignTrade,
        CivicKind::Craftsmanship
    ]));
    assert_eq!(credit_science(&mut w, ROME, 2517), Some(TechKind::Mining));
    assert_eq!(
        credit_culture(&mut w, ROME, 2019),
        Some(CivicKind::CodeOfLaws)
    );
    let p = w.state().players().get(ROME).unwrap();
    assert!(p.tech_queue().eq([TechKind::Writing]));
    assert!(p.civic_queue().eq([CivicKind::Craftsmanship]));
    assert_eq!((p.science_overflow, p.culture_overflow), (17, 19));
    let before = (
        p.tech_progress[TechKind::Writing.index()],
        p.civic_progress[CivicKind::Craftsmanship.index()],
    );
    credit_science(&mut w, ROME, 0);
    credit_culture(&mut w, ROME, 0);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(p.tech_progress[TechKind::Writing.index()], before.0 + 17);
    assert_eq!(
        p.civic_progress[CivicKind::Craftsmanship.index()],
        before.1 + 19
    );
}

#[test]
fn research_queues_advance_on_qins_cross_tree_boost() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let civic = CivicKind::GamesAndRecreation;
    w.set_techs(QIN, r.tech(TechKind::Construction).prereqs);
    w.set_civics(QIN, r.civic(civic).prereqs);
    w.set_tech_queue(QIN, &[TechKind::Construction, TechKind::Writing]);
    w.set_civic_queue(QIN, &[civic, CivicKind::MilitaryTradition]);
    instant_culture(&mut w, QIN, 6803);
    grant_technology(&mut w, QIN, TechKind::Construction);
    let p = w.state().players().get(QIN).unwrap();
    assert!(p.has_civic(civic));
    assert_eq!(p.current_tech, Some(TechKind::Writing));
    assert_eq!(p.current_civic, Some(CivicKind::MilitaryTradition));
}

#[test]
fn civic_title_reports_before_discovery_even_at_the_lifetime_limit() {
    let r = stock_rules();
    let limit = c6_rules::GovernorKind::TITLE_LIMIT;
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_governor_titles(ROME, limit - 1);
    w.set_civics(ROME, r.civic(CivicKind::EarlyEmpire).prereqs);
    w.set_current_civic(ROME, Some(CivicKind::EarlyEmpire));
    for civic in [CivicKind::EarlyEmpire, CivicKind::StateWorkforce] {
        w.consider_governors(ROME);
        grant_civic(&mut w, ROME, civic);
        let p = w.state().players().get(ROME).unwrap();
        assert_eq!(p.governor_titles, limit);
        assert!(!p.governors.considered);
        assert!(p.has_civic(civic));
        assert_eq!(p.current_civic, None);
    }
}

#[test]
fn computer_chooses_on_discovery_and_human_slots_stay_open() {
    use crate::{
        Command::Progression,
        ProgressionOrder::*,
        runtime::{Actions, Controller, Signal},
    };
    use c6_core::{GovernmentKind, PolicyKind};
    #[derive(Debug)]
    struct Play;
    impl Controller for Play {
        fn react(&self, actor: PlayerId, signal: Signal, a: &mut Actions<'_>) {
            assert_eq!(actor, QIN);
            let Signal::CivicCompleted(civic) = signal else {
                assert_eq!(
                    a.state().players().get(actor).unwrap().government,
                    GovernmentKind::ClassicalRepublic
                );
                return;
            };
            assert!(a.state().players().get(actor).unwrap().has_civic(civic));
            let slot = |a: &mut Actions<'_>, index: usize, policy| {
                let s = a.state();
                let position =
                    government::policy_positions(s, s.players().get(actor).unwrap())[index];
                a.issue(Progression(EditPolicySlots {
                    clear: vec![],
                    add: vec![crate::state::PolicyPlacement { policy, position }],
                }))
                .unwrap();
            };
            match civic {
                CivicKind::CodeOfLaws => {
                    slot(a, 0, PolicyKind::Discipline);
                    slot(a, 1, PolicyKind::UrbanPlanning);
                    a.issue(Progression(ChooseCivic {
                        civic: CivicKind::Craftsmanship,
                    }))
                    .unwrap();
                }
                CivicKind::PoliticalPhilosophy => {
                    a.issue(Progression(SetGovernment {
                        government: GovernmentKind::ClassicalRepublic,
                    }))
                    .unwrap();
                    slot(a, 3, PolicyKind::Discipline);
                }
                _ => panic!("unexpected civic"),
            }
        }
    }
    let mut sim = Simulator::from_snapshot(duel());
    sim.runtime_mut().controller = Some(std::sync::Arc::new(Play));
    let mut w = sim.world_mut();
    w.set_human_difficulty(ROME, Some(c6_rules::Difficulty::Prince));
    w.set_human_difficulty(QIN, None);
    for player in [ROME, QIN] {
        assert_eq!(
            instant_culture(&mut w, player, 2100),
            Some(CivicKind::CodeOfLaws)
        );
    }
    let human = w.players().get(ROME).unwrap();
    assert!(human.active_policies.is_empty() && human.current_civic.is_none());
    let computer = w.players().get(QIN).unwrap();
    assert_eq!(computer.current_civic, Some(CivicKind::Craftsmanship));
    assert_eq!(computer.active_policies.len(), 2);
    w.set_turn(35);
    w.set_current_civic(QIN, Some(CivicKind::PoliticalPhilosophy));
    assert_eq!(
        instant_culture(&mut w, QIN, 100000),
        Some(CivicKind::PoliticalPhilosophy)
    );
    let p = w.players().get(QIN).unwrap();
    assert_eq!(p.government, GovernmentKind::ClassicalRepublic);
    let wildcard = government::policy_positions(w.state(), p)[3];
    assert!(
        government::placements(w.state(), p)
            .iter()
            .any(|card| card.position == wildcard && card.policy == PolicyKind::Discipline)
    );
}
