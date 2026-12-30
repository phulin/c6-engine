use super::*;
use c6_core::{CivicKind, GovernmentKind, ResourceKind, TechKind};
use c6_rules::{GovernorKind::Amani, GovernorPromotion::Puppeteer};

#[test]
fn established_ambassador_move_invalidates_both_hosts_and_same_city_promotion_only_once() {
    let (sim, (from, to)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            found(w, A, 2);
            let from = found(w, B, 10);
            let to = found(w, C, 20);
            for minor in [B, C] {
                w.set_met(A, minor);
                w.add_envoys(A, minor, 1);
            }
            {
                w.set_governor_assignment(A, Amani, from);
                w.set_governor_earned(A, Amani, 1);
                w.add_governor_site(A, Amani, from, Amani.turns_to_establish());
            };
            (from, to)
        },
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    assert_eq!(s.suzerain(B), Some(A));
    {
        s.world_mut(&mut context).set_governor_assignment(A, Amani, to);
        s.world_mut(&mut context).add_governor_site(A, Amani, to, Amani.turns_to_establish());
    };
    assert_eq!(s.suzerain(B), None);
    assert_eq!(s.suzerain(C), Some(A));
    {
        s.world_mut(&mut context).add_governor_earned_bits(A, Amani, Puppeteer.bit());
    };
    assert_eq!(s.effective_envoys(A, C), 6);
    s.world_mut(&mut context).add_governor_earned_bits(A, Amani, Puppeteer.bit());
    s.world_mut(&mut context).advance_governors(A);
    s.world_mut(&mut context).unassign_governor(A, to);
    assert_eq!(s.effective_envoys(A, C), 1);
    assert!(s.cities().get(from).is_some());
}

#[test]
fn typed_player_writes_emit_once_per_research_or_policy_batch_and_skip_repeated_grants() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |_| ());
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    {
        let mut w = s.world_mut(&mut context);
        {
            w.grant_tech(A, TechKind::Mining);
            w.grant_civic(A, CivicKind::Craftsmanship);
        };
        w.edit_player(A, |p| {
            p.revealed_resources.insert(ResourceKind::Oil.index());
            p.government_legacies
                .insert(GovernmentKind::Chiefdom.index());
            p.active_policies_mut()
                .push(c6_core::PolicyKind::Discipline);
            p.arsenal.weapons[0] = 1;
        });
        {
            w.set_era_score(A, 7);
        };
    }
    {
        let mut w = s.world_mut(&mut context);
        assert!(!w.grant_tech(A, TechKind::Mining));
        assert!(!w.grant_civic(A, CivicKind::Craftsmanship));
        w.edit_player(A, |p| {
            assert!(!p.revealed_resources.insert(ResourceKind::Oil.index()));
            assert!(
                !p.government_legacies
                    .insert(GovernmentKind::Chiefdom.index())
            );
            p.set_government(GovernmentKind::Chiefdom);
            p.set_gold(2500);
        });
    }
    s.world_mut(&mut context)
        .update_player_sight(A, |sight, _, _| {
            sight.discovered.insert(plot(8).index());
            sight.visible.insert(plot(8).index());
            sight.detection.insert(plot(8).index());
        });
    assert!(
        s.players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(8).index())
    );
}
