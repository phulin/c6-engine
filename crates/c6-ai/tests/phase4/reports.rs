use super::*;
use c6_rules::{Device, Era, WeaponProject};
use c6_sim::{ReligionOrder, progression};
use c6_state::{
    ProductionItem,
    intelligence::{Contact, Incident, Report},
};

fn contact(w: &mut WorldMut<'_>, observer: PlayerId, subject: PlayerId, level: u8) {
    w.set_met(observer, subject);
    w.edit_intelligence(|i| {
        i.record(
            observer,
            subject,
            Contact {
                since: 1,
                level,
                source: (level > 0).then_some(Source::Mission),
                citizen: None,
            },
        )
    });
}

#[test]
fn unfiltered_reports_use_the_saved_contact_and_settler_creation_waits() {
    let ids = stock_rules().1;
    let (mut sim, _) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        contact(w, B, A, 0);
        contact(w, C, A, 3);
        let mut p = w.player_mut(A).unwrap();
        p.set_faith(5000);
        p.set_policy_unlocked_this_turn(true);
        p.insert_civic(ids.c_political_philosophy);
    });
    let belief = ids.belief_religious_settlements;
    sim.execute(
        A,
        Command::Religion(ReligionOrder::FoundPantheon { belief }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::SetGovernment {
            government: ids.autocracy,
        }),
    )
    .unwrap();
    assert!(view(&sim, A).gossip_reports().is_empty());
    assert_eq!(view(&sim, B).gossip_reports().len(), 1);
    assert_eq!(
        view(&sim, B).gossip_reports()[0].kind,
        Gossip::Pantheon(belief)
    );
    let s = view(&sim, C);
    let messages = s.gossip_reports();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].kind, Gossip::Government(ids.autocracy));
    assert_eq!(messages[1].contact.source, Some(Source::Mission));
    assert!(
        sim.state()
            .intelligence()
            .pending
            .iter()
            .any(|i| i.kind == Gossip::Settler(ids.settler))
    );
    let restored = reload(&sim, A, 1);
    assert_eq!(restored.state().intelligence(), sim.state().intelligence());
}

#[test]
fn first_power_includes_surplus_and_is_not_repeated_after_a_blackout() {
    let r = stock_rules().0;
    let renewable = r
        .improvements
        .iter()
        .find(|d| d.renewable_power > 0)
        .unwrap()
        .kind;
    let (sim, city) = scenario(&[MAJOR; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        contact(w, B, A, 2);
        w.set_improvement(plot(3), renewable);
        economy::power::settle(r, w, A);
        assert!(w.state().cities().get(city).unwrap().ever_generated_power);
        assert_eq!(w.state().cities().get(city).unwrap().power_demand, 0);
        city
    });
    let mut state = reload(&sim, A, 1).snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for pillaged in [true, false] {
        w.set_improvement_pillaged(plot(3), pillaged);
        economy::power::settle(r, &mut w, A);
    }
    assert_eq!(
        state
            .intelligence()
            .pending
            .iter()
            .filter(|i| i.kind == Gossip::Power(city))
            .count(),
        1
    );
}

#[test]
fn project_start_is_first_investment_and_weapon_report_is_the_grant() {
    let (r, ids) = stock_rules();
    let device = Device::Nuclear;
    let project = |effect| {
        r.projects
            .iter()
            .find(|d| d.weapon == Some(effect))
            .unwrap()
    };
    let unlock = project(WeaponProject::Unlock(device));
    let build = project(WeaponProject::Produce(device, ids.uranium));
    let (mut sim, home) = scenario(&[MAJOR; 3], |w| {
        let city = found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        contact(w, B, A, 4);
        contact(w, C, A, 3);
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(ids.rocketry);
        p.insert_tech(unlock.prereq_tech.unwrap());
        p.strategic_stock_mut()[ids.uranium.index()] = 2 * device.cost();
        city
    });
    let item = ProductionItem::Project(unlock.kind);
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction { city: home, item }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    assert!(state.intelligence().pending.is_empty());
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for credit in [100, 100, 2_000_000] {
        economy::credit_production(r, &mut w, sim.runtime(), home, credit);
    }
    for _ in 0..2 {
        economy::complete_item(
            r,
            &mut w,
            sim.runtime(),
            home,
            ProductionItem::Project(build.kind),
        );
    }
    let sim = Simulator::from_snapshot(state);
    assert_eq!(
        sim.state()
            .intelligence()
            .pending
            .iter()
            .filter(|i| i.kind == Gossip::Project(unlock.kind))
            .count(),
        1
    );
    let high = view(&sim, B);
    assert_eq!(
        high.gossip_reports()
            .iter()
            .map(|r| r.kind)
            .collect::<Vec<_>>(),
        [Gossip::WeaponBuilt(1); 2]
    );
    assert!(view(&sim, C).gossip_reports().is_empty());
}

#[test]
fn research_obsolescence_uses_personal_era_and_priority_counts_types_across_payloads() {
    let (r, ids) = stock_rules();
    let mut sim = setup(|w| {
        contact(w, A, B, 3);
        let mut p = w.player_mut(B).unwrap();
        p.set_current_tech(Some(ids.mining));
        progression::credit_science(r, w, B, 100_000);
        let mut p = w.player_mut(B).unwrap();
        p.set_current_civic(Some(ids.c_code_of_laws));
        progression::credit_culture(r, w, B, 100_000);
        let mut p = w.player_mut(B).unwrap();
        p.set_era(Era::Classical);
        p.set_current_tech(Some(ids.animal_husbandry));
        progression::credit_science(r, w, B, 100_000);
        let mut p = w.player_mut(B).unwrap();
        p.set_era(Era::Medieval);
        p.set_current_civic(Some(ids.c_state_workforce));
        progression::credit_culture(r, w, B, 100_000);
        let previous = Report {
            kind: Gossip::Technology(ids.archery),
            turn: 0,
            subject: Some(B),
            other: None,
            contact: w.state().intelligence().contact(A, B).unwrap(),
        };
        w.edit_intelligence(|i| i.deliver(A, previous));
    });
    let q = &sim.state().intelligence().pending;
    assert_eq!(
        q.iter().map(|i| i.kind).collect::<Vec<_>>(),
        [
            Gossip::Technology(ids.mining),
            Gossip::Civic(ids.c_code_of_laws),
            Gossip::Technology(ids.animal_husbandry),
        ]
    );
    sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    assert_eq!(
        view(&sim, A).gossip_reports()[1].kind,
        Gossip::Civic(ids.c_code_of_laws)
    );
}

#[test]
fn city_raze_qualifies_via_the_previous_owner_but_conquest_and_liberation_do_not() {
    let city = CityId::new(42);
    let sim = setup(|w| {
        contact(w, A, B, 4);
        w.edit_intelligence(|i| {
            for kind in [
                Gossip::Liberated(city),
                Gossip::Conquered(city),
                Gossip::Razed,
            ] {
                i.pending.push(Incident {
                    spy: None,
                    plot: None,
                    concert: None,
                    turn: 1,
                    kind,
                    subject: C,
                    other: Some(B),
                });
            }
        });
    });
    let mut sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    let news = view(&sim, A).gossip_reports()[0];
    assert_eq!(
        (news.kind, news.subject, news.other),
        (Gossip::Razed, None, Some(B))
    );
    assert!(view(&sim, C).gossip_reports().is_empty());
}

#[test]
fn third_earned_promotion_checks_the_previous_unit_level_and_domain() {
    let (r, ids) = stock_rules();
    for kind in [ids.warrior, ids.galley] {
        for level in [1, 2] {
            let (mut sim, id) = scenario(&[MAJOR; 2], |w| {
                found(w, A, 2);
                found(w, B, 15);
                contact(w, B, A, 3);
                let id = spawn(w, A, kind, 5);
                w.edit_unit(id, |u| {
                    for _ in 0..level {
                        u.xp = u.xp_for_next_level();
                        let p = r
                            .promotions
                            .iter()
                            .find(|p| progression::can_promote(r, u, p.kind))
                            .unwrap();
                        u.promotions.insert(p.kind.index());
                        u.level += 1;
                    }
                    u.xp = u.xp_for_next_level();
                });
                id
            });
            let u = sim.state().units().get(id).unwrap();
            let promotion = r
                .promotions
                .iter()
                .find(|p| progression::can_promote(r, u, p.kind))
                .unwrap()
                .kind;
            sim.execute(
                A,
                Command::Unit(UnitOrder::PromoteUnit {
                    unit: id,
                    promotion,
                }),
            )
            .unwrap();
            let expected = if kind == ids.galley {
                Gossip::NavalPromotion(kind, promotion)
            } else {
                Gossip::LandPromotion(kind, promotion)
            };
            assert_eq!(
                sim.state()
                    .intelligence()
                    .pending
                    .iter()
                    .any(|i| i.kind == expected),
                level == 2
            );
        }
    }
}

#[test]
fn religion_founding_is_public_but_the_empire_majority_requires_secret_access() {
    let ids = stock_rules().1;
    let (sim, rel) = scenario(&[MAJOR; 3], |w| {
        let city = found(w, A, 3);
        found(w, B, 13);
        found(w, C, 21);
        contact(w, B, A, 0);
        contact(w, C, A, 3);
        let prophet = spawn(w, A, ids.great_prophet, 3);
        progression::religion::apply_found_religion(
            w,
            A,
            prophet,
            city,
            ids.belief_tithe,
            ids.belief_choral_music,
        )
    });
    for observer in [B, C] {
        let v = view(&sim, observer);
        assert_eq!(v.gossip_reports()[0].kind, Gossip::ReligionFounded(rel));
    }
    assert_eq!(
        sim.state()
            .intelligence()
            .pending
            .iter()
            .filter(|item| item.kind == Gossip::Majority(rel))
            .count(),
        1
    );
}

#[test]
fn first_construction_updates_local_counts_without_competing_for_the_research_report() {
    let (r, ids) = stock_rules();
    let (sim, _) = scenario(&[MAJOR; 3], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 12);
        let c = found(w, C, 21);
        contact(w, C, A, 3);
        contact(w, C, B, 1);
        contact(w, B, C, 1);
        w.player_mut(C).unwrap().set_era(Era::Industrial);
        for (city, kind) in [(a, ids.archer), (b, ids.archer), (c, ids.galley)] {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, w, &rt, city, ProductionItem::Unit(kind));
        }
        w.player_mut(A).unwrap().set_current_tech(Some(ids.mining));
        progression::credit_science(r, w, A, 100_000);
    });
    let s = sim.state();
    for (owner, kind) in [(A, ids.archer), (B, ids.archer), (C, ids.galley)] {
        assert_eq!(s.players().get(owner).unwrap().unit_built_count(kind), 1);
    }
    let queue = &s.intelligence().pending;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].kind, Gossip::Technology(ids.mining));
    let restored = reload(&sim, C, 1);
    assert_eq!(restored.state().intelligence().pending, *queue);
}

#[test]
fn one_of_two_concerts_is_reported_and_only_by_host_visibility() {
    use c6_state::intelligence::ConcertRecord;

    let sim = setup(|w| {
        contact(w, A, B, 2);
        // Access to the performer alone never qualifies a second observer.
        contact(w, C, A, 4);
        contact(w, C, B, 1);
        w.edit_intelligence(|i| {
            for (city, name) in [
                (CityId::new(1), "Middle Beats"),
                (CityId::new(2), "Petit Books"),
            ] {
                i.pending.push(Incident {
                    spy: None,
                    plot: None,
                    concert: Some(i.concerts.len()),
                    turn: 1,
                    kind: Gossip::Concert(city, 2),
                    subject: B,
                    other: Some(A),
                });
                i.concerts.push(ConcertRecord {
                    turn: 1,
                    host: B,
                    performer: A,
                    city,
                    name: name.into(),
                    stars: 2,
                });
            }
        });
    });
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, Command::EndTurn).unwrap();
    assert_eq!(sim.state().intelligence().concerts.len(), 2);
    assert_eq!(view(&sim, A).gossip_reports().len(), 1);
    assert_eq!(view(&sim, A).gossip_band_name(0), Some("Middle Beats"));
    assert_eq!(view(&sim, A).gossip_band_name(1), None);
    for observer in [B, C] {
        assert!(view(&sim, observer).gossip_reports().is_empty());
        assert_eq!(view(&sim, observer).gossip_band_name(0), None);
    }
}

#[test]
fn moon_landing_archives_culture_completion_before_public_launch_news() {
    use c6_state::intelligence::Occurrence;
    let (r, ids) = stock_rules();
    scenario(&[MAJOR; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 16);
        contact(w, B, A, 0);
        let mut p = w.player_mut(A).unwrap();
        p.space_mut().space_stage = 1;
        p.set_current_civic(Some(ids.c_code_of_laws));
        p.set_civic_progress_precise(
            ids.c_code_of_laws.index(),
            19 * 256 * c6_state::income::TICK,
        );
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::Project(ids.moon_landing));
        let intel = w.state().intelligence();
        let launch = Gossip::SpaceProject(ids.moon_landing);
        assert!(
            matches!(intel.occurrences(), [.., Occurrence::Incident(civic), Occurrence::Incident(space)]
            if civic.kind == Gossip::Civic(ids.c_code_of_laws) && space.kind == launch)
        );
        assert_eq!(intel.reports(B).len(), 1);
        assert_eq!(intel.reports(B)[0].kind, launch);
    });
}
