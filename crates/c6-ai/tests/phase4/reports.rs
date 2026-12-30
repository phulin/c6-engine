use super::*;
use c6_core::{BeliefId, CivicKind, GovernmentKind, ProjectKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Device, Era, WeaponProject};
use c6_sim::state::{
    ProductionItem,
    intelligence::{Contact, Incident, Report},
};
use c6_sim::{ReligionOrder, progression};

fn contact(w: &mut WorldMut<'_>, observer: PlayerId, subject: PlayerId, level: u8) {
    w.set_met(observer, subject);
    w.intelligence_mut().record(
        observer,
        subject,
        Contact {
            since: 1,
            level,
            source: (level > 0).then_some(Source::Mission),
            citizen: None,
        },
    );
}

#[test]
fn unfiltered_reports_use_the_saved_contact_and_settler_creation_waits() {
    let (mut sim, _) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        contact(w, B, A, 0);
        contact(w, C, A, 3);
        let p = w.player_mut(A).unwrap();
        p.set_faith(5000);
        p.policy_unlocked_this_turn = true;
        p.civics.insert(CivicKind::PoliticalPhilosophy.index());
    });
    let belief = BeliefId::ReligiousSettlements;
    sim.execute(
        A,
        Command::Religion(ReligionOrder::FoundPantheon { belief }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::SetGovernment {
            government: GovernmentKind::Autocracy,
        }),
    )
    .unwrap();
    assert!(sim.state().intelligence().reports(A).is_empty());
    assert_eq!(sim.state().intelligence().reports(B).len(), 1);
    assert_eq!(
        sim.state().intelligence().reports(B)[0].kind,
        Gossip::Pantheon(belief)
    );
    let messages = sim.state().intelligence().reports(C);
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[1].kind,
        Gossip::Government(GovernmentKind::Autocracy)
    );
    assert_eq!(messages[1].contact.source, Some(Source::Mission));
    assert!(
        sim.state()
            .intelligence()
            .pending
            .iter()
            .any(|i| i.kind == Gossip::Settler(UnitKind::Settler))
    );
    let restored = reload(&sim, A, 1);
    assert_eq!(restored.state().intelligence(), sim.state().intelligence());
}

#[test]
fn first_power_includes_surplus_and_is_not_repeated_after_a_blackout() {
    let r = stock_rules();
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
        economy::power::settle(w, A);
        assert!(w.state().cities().get(city).unwrap().ever_generated_power);
        assert_eq!(w.state().cities().get(city).unwrap().power_demand, 0);
        city
    });
    let mut state = reload(&sim, A, 1).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for pillaged in [true, false] {
        w.set_improvement_pillaged(plot(3), pillaged);
        economy::power::settle(&mut w, A);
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
    let r = stock_rules();
    let device = Device::Nuclear;
    let project = |effect| {
        r.projects
            .iter()
            .find(|d| d.weapon == Some(effect))
            .unwrap()
    };
    let unlock = project(WeaponProject::Unlock(device));
    let build = project(WeaponProject::Produce(device, ResourceKind::Uranium));
    let (mut sim, home) = scenario(&[MAJOR; 3], |w| {
        let city = found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        contact(w, B, A, 4);
        contact(w, C, A, 3);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(TechKind::Rocketry.index());
        p.techs.insert(unlock.prereq_tech.unwrap().index());
        p.strategic_stock[ResourceKind::Uranium.index()] = 2 * device.cost();
        city
    });
    let item = ProductionItem::Project(unlock.kind);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city: home,
            item,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    assert!(state.intelligence().pending.is_empty());
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for credit in [100, 100, 2_000_000] {
        economy::credit_production(&mut w, home, credit);
    }
    for _ in 0..2 {
        economy::complete_item(&mut w, home, ProductionItem::Project(build.kind));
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
    assert_eq!(
        sim.state()
            .intelligence()
            .reports(B)
            .iter()
            .map(|r| r.kind)
            .collect::<Vec<_>>(),
        [Gossip::WeaponBuilt(1); 2]
    );
    assert!(sim.state().intelligence().reports(C).is_empty());
}

#[test]
fn research_obsolescence_uses_personal_era_and_priority_counts_types_across_payloads() {
    let mut sim = setup(|w| {
        contact(w, A, B, 3);
        let p = w.player_mut(B).unwrap();
        p.set_current_tech(Some(TechKind::Mining));
        progression::credit_science(w, B, 100_000);
        let p = w.player_mut(B).unwrap();
        p.set_current_civic(Some(CivicKind::CodeOfLaws));
        progression::credit_culture(w, B, 100_000);
        let p = w.player_mut(B).unwrap();
        p.era = Era::Classical;
        p.set_current_tech(Some(TechKind::AnimalHusbandry));
        progression::credit_science(w, B, 100_000);
        let p = w.player_mut(B).unwrap();
        p.era = Era::Medieval;
        p.set_current_civic(Some(CivicKind::StateWorkforce));
        progression::credit_culture(w, B, 100_000);
        let previous = Report {
            kind: Gossip::Technology(TechKind::Archery),
            turn: 0,
            subject: Some(B),
            other: None,
            contact: w.state().intelligence().contact(A, B).unwrap(),
        };
        w.intelligence_mut().deliver(A, previous);
    });
    let q = &sim.state().intelligence().pending;
    assert_eq!(
        q.iter().map(|i| i.kind).collect::<Vec<_>>(),
        [
            Gossip::Technology(TechKind::Mining),
            Gossip::Civic(CivicKind::CodeOfLaws),
            Gossip::Technology(TechKind::AnimalHusbandry),
        ]
    );
    sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    assert_eq!(
        sim.state().intelligence().reports(A)[1].kind,
        Gossip::Civic(CivicKind::CodeOfLaws)
    );
}

#[test]
fn city_raze_qualifies_via_the_previous_owner_but_conquest_and_liberation_do_not() {
    let city = CityId::new(42);
    let sim = setup(|w| {
        contact(w, A, B, 4);
        {
            let i = w.intelligence_mut();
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
        };
    });
    let mut sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    let news = sim.state().intelligence().reports(A)[0];
    assert_eq!(
        (news.kind, news.subject, news.other),
        (Gossip::Razed, None, Some(B))
    );
    assert!(sim.state().intelligence().reports(C).is_empty());
}

#[test]
fn third_earned_promotion_checks_the_previous_unit_level_and_domain() {
    let r = stock_rules();
    for kind in [UnitKind::Warrior, UnitKind::Galley] {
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
            let expected = if kind == UnitKind::Galley {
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
    let (sim, rel) = scenario(&[MAJOR; 3], |w| {
        let city = found(w, A, 3);
        found(w, B, 13);
        found(w, C, 21);
        contact(w, B, A, 0);
        contact(w, C, A, 3);
        let prophet = spawn(w, A, UnitKind::GreatProphet, 3);
        progression::religion::apply_found_religion(
            w,
            A,
            prophet,
            city,
            BeliefId::Tithe,
            BeliefId::ChoralMusic,
        )
    });
    for observer in [B, C] {
        assert_eq!(
            sim.state().intelligence().reports(observer)[0].kind,
            Gossip::ReligionFounded(rel)
        );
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
    let (sim, _) = scenario(&[MAJOR; 3], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 12);
        let c = found(w, C, 21);
        contact(w, C, A, 3);
        contact(w, C, B, 1);
        contact(w, B, C, 1);
        w.player_mut(C).unwrap().era = Era::Industrial;
        for (city, kind) in [
            (a, UnitKind::Archer),
            (b, UnitKind::Archer),
            (c, UnitKind::Galley),
        ] {
            economy::complete_item(w, city, ProductionItem::Unit(kind));
        }
        w.player_mut(A)
            .unwrap()
            .set_current_tech(Some(TechKind::Mining));
        progression::credit_science(w, A, 100_000);
    });
    let s = sim.state();
    for (owner, kind) in [
        (A, UnitKind::Archer),
        (B, UnitKind::Archer),
        (C, UnitKind::Galley),
    ] {
        assert_eq!(s.players().get(owner).unwrap().unit_built_count(kind), 1);
    }
    let queue = &s.intelligence().pending;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].kind, Gossip::Technology(TechKind::Mining));
    let restored = reload(&sim, C, 1);
    assert_eq!(restored.state().intelligence().pending, *queue);
}

#[test]
fn one_of_two_concerts_is_reported_and_only_by_host_visibility() {
    use c6_sim::state::intelligence::ConcertRecord;

    let sim = setup(|w| {
        contact(w, A, B, 2);
        // Access to the performer alone never qualifies a second observer.
        contact(w, C, A, 4);
        contact(w, C, B, 1);
        {
            let i = w.intelligence_mut();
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
        };
    });
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, Command::EndTurn).unwrap();
    assert_eq!(sim.state().intelligence().concerts.len(), 2);
    assert_eq!(sim.state().intelligence().reports(A).len(), 1);
    assert_eq!(
        sim.state().intelligence().band_name(A, 0),
        Some("Middle Beats")
    );
    assert_eq!(sim.state().intelligence().band_name(A, 1), None);
    for observer in [B, C] {
        assert!(sim.state().intelligence().reports(observer).is_empty());
        assert_eq!(sim.state().intelligence().band_name(observer, 0), None);
    }
}

#[test]
fn moon_landing_archives_culture_completion_before_public_launch_news() {
    use c6_sim::state::intelligence::Occurrence;
    scenario(&[MAJOR; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 16);
        contact(w, B, A, 0);
        let p = w.player_mut(A).unwrap();
        p.space.space_stage = 1;
        p.set_current_civic(Some(CivicKind::CodeOfLaws));
        p.set_civic_progress_precise(
            CivicKind::CodeOfLaws.index(),
            19 * 256 * c6_sim::state::income::TICK,
        );
        economy::complete_item(w, city, ProductionItem::Project(ProjectKind::MoonLanding));
        let intel = w.state().intelligence();
        let launch = Gossip::SpaceProject(ProjectKind::MoonLanding);
        assert!(
            matches!(intel.occurrences(), [.., Occurrence::Incident(civic), Occurrence::Incident(space)]
            if civic.kind == Gossip::Civic(CivicKind::CodeOfLaws) && space.kind == launch)
        );
        assert_eq!(intel.reports(B).len(), 1);
        assert_eq!(intel.reports(B)[0].kind, launch);
    });
}
