use super::*;
use c6_rules::{GovernorKind::Amani, GovernorPromotion::Puppeteer};
use c6_state::{Delta, DirtyMask};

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
            w.edit_governors(A, |gov, posts| {
                posts[Amani as usize] = from;
                gov.earned[Amani as usize] = 1;
                gov.sites.push((Amani, from, Amani.turns_to_establish()));
            });
            (from, to)
        },
    );
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let changed = |log: &DeltaLog| {
        log.entries()
            .iter()
            .filter_map(|d| match *d {
                Delta::DiplomacyChanged { a: A, b } => Some(b),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(s.suzerain(B), Some(A));
    s.world_mut(&mut log).edit_governors(A, |gov, posts| {
        posts[Amani as usize] = to;
        gov.sites.push((Amani, to, Amani.turns_to_establish()));
    });
    assert_eq!(s.suzerain(B), None);
    assert_eq!(s.suzerain(C), Some(A));
    assert_eq!(changed(&log), [B, C]);
    assert!(log.dirty().has(DirtyMask::AMENITIES));
    assert_eq!(sim.runtime().dirty_visibility_mask(&s, &log).count(), 3);
    log.clear();
    s.world_mut(&mut log).edit_governors(A, |gov, _| {
        gov.earned[Amani as usize] |= Puppeteer.bit();
    });
    assert_eq!(changed(&log), [C]);
    assert_eq!(s.effective_envoys(A, C), 6);
    log.clear();
    s.world_mut(&mut log)
        .edit_governors(A, |gov, _| gov.earned[Amani as usize] |= Puppeteer.bit());
    assert!(changed(&log).is_empty());
    s.world_mut(&mut log).advance_governors(A);
    assert!(changed(&log).is_empty());
    s.world_mut(&mut log).unassign_governor(A, to);
    assert_eq!(changed(&log), [C]);
    assert_eq!(s.effective_envoys(A, C), 1);
    assert!(s.cities().get(from).is_some());
}

#[test]
fn typed_player_writes_emit_once_per_research_or_policy_batch_and_skip_repeated_grants() {
    let (_, ids) = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |_| ());
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    {
        let mut w = s.world_mut(&mut log);
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(ids.mining);
        p.insert_civic(ids.c_craftsmanship);
        p.insert_revealed_resource(ids.oil);
        p.insert_government_legacy(ids.chiefdom);
        p.active_policies_mut().push(ids.discipline);
        p.arsenal_mut().weapons[0] = 1;
        p.ages_mut().era_score = 7;
    }
    assert_eq!(
        log.entries(),
        &[
            Delta::PlayerChanged { player: A },
            Delta::PlayerResearchChanged { player: A },
            Delta::PlayerPoliciesChanged { player: A },
            Delta::ArsenalChanged { player: A },
            Delta::AgeChanged { player: A },
        ]
    );
    assert!(log.dirty().has(DirtyMask::VISIBILITY));
    log.clear();
    {
        let mut w = s.world_mut(&mut log);
        let mut p = w.player_mut(A).unwrap();
        assert!(!p.insert_tech(ids.mining));
        assert!(!p.insert_civic(ids.c_craftsmanship));
        assert!(!p.insert_revealed_resource(ids.oil));
        assert!(!p.insert_government_legacy(ids.chiefdom));
        p.set_government(ids.chiefdom);
        p.set_gold(2500);
    }
    assert_eq!(log.entries(), &[Delta::PlayerChanged { player: A }]);
    assert!(log.dirty().is_empty());
    log.clear();
    s.world_mut(&mut log).update_player_sight(A, |sight, _, _| {
        sight.discovered.insert(plot(8).index());
        sight.visible.insert(plot(8).index());
        sight.detection.insert(plot(8).index());
    });
    assert_eq!(log.entries(), &[Delta::FogUpdated { player: A }]);
}
