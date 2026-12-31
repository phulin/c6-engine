use super::*;
use c6_rules::{Dedication, Era::*, GovernorKind, GovernorPromotion};
use c6_sim::ProgressionOrder;
use c6_sim::progression::{
    self,
    ages::{self, Moment, Recruitment},
};
use c6_sim::state::MomentKey;

#[path = "history/military.rs"]
mod military;
#[path = "history/ownership.rs"]
mod ownership;

fn score(state: &GameState, id: PlayerId) -> u32 {
    state.players().get(id).unwrap().ages.era_score
}

#[test]
fn first_research_is_independent_by_tree_and_item_era_even_when_backfilling() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        for (era, expected) in [(Ancient, 0), (Future, 4), (Classical, 8), (Medieval, 12)] {
            for id in [A, B] {
                for t in r.techs.iter().filter(|t| t.era == era).take(2) {
                    w.set_current_tech(id, Some(t.kind));
                    let cost = progression::scaled_research_cost(t.cost, era, Ancient);
                    assert_eq!(progression::credit_science(w, id, cost), Some(t.kind));
                }
                for c in r.civics.iter().filter(|c| c.era == era).take(2) {
                    w.set_current_civic(id, Some(c.kind));
                    let cost = progression::scaled_research_cost(c.cost, era, Ancient);
                    assert_eq!(progression::credit_culture(w, id, cost), Some(c.kind));
                }
            }
            assert_eq!(score(w.state(), A), expected);
            assert_eq!(score(w.state(), B), expected / 2);
        }
        progression::activate_era(w, A);
        assert_eq!(w.state().players().get(A).unwrap().era, Future);
    });
}

#[test]
fn boost_completions_count_eliminated_and_minor_rivals_and_stack_quest_points() {
    let r = stock_rules();
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let t = r.techs.iter().find(|t| t.era == Medieval).unwrap();
            let c = r.civics.iter().find(|c| c.era == Classical).unwrap();
            w.grant_tech(B, t.kind);
            w.set_alive(B, false);
            w.grant_civic(C, c.kind);
            w.set_dedication(A, Dedication::FreeInquiry);
            w.set_dedication(A, Dedication::PenBrushAndVoice);
            w.set_tech_progress(
                A,
                t.kind.index(),
                progression::scaled_research_cost(t.cost, t.era, Ancient) - 1,
            );
            w.set_civic_progress(
                A,
                c.kind.index(),
                progression::scaled_research_cost(c.cost, c.era, Ancient) - 1,
            );
            assert!(progression::boost_tech(w, A, t.kind));
            assert_eq!(score(w.state(), A), 2);
            assert!(progression::boost_civic(w, A, c.kind));
            assert_eq!(score(w.state(), A), 4);
            assert!(!progression::boost_civic(w, A, c.kind));
            ages::record(w, C, Moment::Civic(c.era));
            assert_eq!(score(w.state(), C), 0);
        },
    );
}

#[test]
fn each_government_tier_scores_once_after_restore_and_policy_changes_score_nothing() {
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 16);
        w.set_world_era(Future);
        for id in [A, B] {
            for c in &r.civics {
                w.grant_civic(id, c.kind);
            }
        }
    });
    for id in [A, B] {
        let mut state: GameState =
            serde_json::from_value(serde_json::to_value(sim.state()).unwrap()).unwrap();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(id);
        sim = Simulator::from_snapshot(state);
        for tier in 1..=4 {
            let mut choices = r.governments.iter().filter(|g| g.tier == tier);
            let first = choices.next().unwrap().kind;
            let second = choices.next().unwrap().kind;
            // Announcing the next tier before enactment cannot claim its first.
            let mut preview = sim.snapshot();
            ages::record(
                &mut preview.world_mut(&mut c6_sim::SimRuntime::setup()),
                id,
                Moment::GovernmentTier(tier),
            );
            assert_eq!(score(&preview, id), score(sim.state(), id));
            assert_eq!(preview.history(), sim.state().history());
            for government in [first, second] {
                let mut state = sim.snapshot();
                let mut context = c6_sim::SimRuntime::setup();
                let turn = state.turn() + 1;
                let mut w = state.world_mut(&mut context);
                w.set_turn(turn);
                w.set_policy_unlocked_this_turn(id, true);
                sim = Simulator::from_snapshot(state);
                sim.execute(
                    id,
                    Command::Progression(ProgressionOrder::SetGovernment { government }),
                )
                .unwrap();
                sim.execute(
                    id,
                    Command::Progression(ProgressionOrder::SetPolicies { policies: vec![] }),
                )
                .unwrap();
                assert_eq!(
                    score(sim.state(), id),
                    u32::from(tier) * if id == A { 3 } else { 2 }
                );
            }
            let mut entries = sim.state().government_moments(id);
            let item = entries.nth(usize::from(tier - 1)).unwrap();
            assert_eq!(item.government, first);
            assert_eq!(item.tier, tier);
            assert_eq!(item.world_first, id == A);
            assert_eq!(item.world_era, Future);
            assert_eq!(item.era_score, if id == A { 3 } else { 2 });
            assert!(entries.next().is_none());
            assert!(
                sim.state()
                    .history()
                    .contains(&(id, MomentKey::GovernmentTier(tier)))
            );
        }
    }
}

#[test]
fn appointment_and_promotion_moments_are_personal_and_only_the_first_full_tree_scores() {
    for leader in [None, Some(c6_rules::Leader::Suleiman)] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, B, 17);
            let city = found(w, A, 2);
            w.set_leader(A, leader);
            w.set_governor_titles(A, 17 + u8::from(leader.is_some()));
            w.set_world_era(Future);
            city
        });
        for governor in GovernorKind::ALL {
            if governor == GovernorKind::Ibrahim && leader.is_none() {
                continue;
            }
            assert_eq!(score(sim.state(), A), 0);
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::AppointGovernor { governor: governor }),
            )
            .unwrap();
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::AssignGovernor { governor, city }),
            )
            .unwrap();
        }
        assert_eq!(score(sim.state(), A), 1);
        for g in [GovernorKind::Victor, GovernorKind::Magnus] {
            for &promotion in GovernorPromotion::ALL.iter().filter(|p| p.governor() == g) {
                sim.execute(
                    A,
                    Command::Progression(ProgressionOrder::PromoteGovernor { promotion }),
                )
                .unwrap();
            }
            assert_eq!(score(sim.state(), A), 2);
        }
    }
}

#[test]
fn taj_mahal_applies_to_world_first_and_half_patronage_but_excludes_sky_and_stars() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let taj = r.wonders.iter().find(|d| d.key == "taj_mahal").unwrap();
        w.complete_wonder(taj.kind, city, plot(3));
        w.set_dedication(A, Dedication::SkyAndStars);
        let tech = r.techs.iter().find(|t| t.era == Industrial).unwrap();
        w.set_current_tech(A, Some(tech.kind));
        progression::credit_science(
            w,
            A,
            progression::scaled_research_cost(tech.cost, tech.era, Ancient),
        );
        assert_eq!(score(w.state(), A), 3);
        w.add_city_building(city, c6_core::BuildingKind::Amphitheater);
        w.change_person_points(A, c6_rules::GreatPersonClass::Writer, 5900);
        progression::great_people::settle_great_people(w, A);
        assert_eq!(score(w.state(), A), 5);
        for (method, points) in [
            (Recruitment::Faith { percent: 49 }, 2),
            (Recruitment::Gold { percent: 50 }, 5),
            (Recruitment::Faith { percent: 100 }, 5),
        ] {
            let before = score(w.state(), A);
            ages::record(
                w,
                A,
                Moment::GreatPerson {
                    person: c6_rules::great_people::IndividualId(0),
                    plot: plot(2),
                    method,
                },
            );
            let item = w
                .state()
                .great_people()
                .recruitment_moments(A)
                .last()
                .unwrap();
            assert_eq!(item.era_score, points - 1);
            assert_eq!(score(w.state(), A) - before, points);
        }
    });
}

#[path = "history/settlement.rs"]
mod settlement;

#[path = "history/exploration.rs"]
mod exploration;

#[test]
fn emergency_members_and_targets_score_on_each_hostile_victory() {
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_world_era(Future);
        for n in 1..=2 {
            ages::record(w, A, Moment::EmergencyMember);
            ages::record(w, B, Moment::EmergencyTarget);
            assert_eq!(score(w.state(), A), 3 * n);
            assert_eq!(score(w.state(), B), 4 * n);
        }
    });
}

#[path = "history/routes.rs"]
mod routes;
