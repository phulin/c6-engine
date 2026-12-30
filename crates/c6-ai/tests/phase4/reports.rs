use super::*;
use c6_core::{BeliefId, CivicKind, GovernmentKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Device, Era, WeaponProject};
use c6_sim::state::{ProductionItem, intelligence::Contact};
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

fn ready(w: &mut WorldMut<'_>, city: CityId) {
    w.edit_player(A, |p| {
        p.set_current_tech(Some(TechKind::Pottery));
        p.set_current_civic(Some(CivicKind::CodeOfLaws));
    });
    w.edit_city(city, |c| {
        c.queue.push(c6_sim::state::ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Warrior),
            cost: 4000,
            progress: 0,
            fraction: 0,
        })
    });
}

#[test]
fn unfiltered_reports_use_the_saved_contact_and_settler_creation_waits() {
    let (mut sim, _) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        contact(w, B, A, 0);
        contact(w, C, A, 3);
        w.edit_player(A, |p| {
            p.set_faith(5000);
            p.policy_unlocked_this_turn = true;
        });
        w.edit_player_facts(A, |p| {
            p.civics.insert(CivicKind::PoliticalPhilosophy.index());
        });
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
    assert!(sim.state().intelligence().known_gossip(A).is_empty());
    assert_eq!(sim.state().intelligence().known_gossip(B).len(), 1);
    assert_eq!(
        sim.state().intelligence().known_gossip(B)[0].kind,
        Gossip::Pantheon(belief)
    );
    let messages = sim.state().intelligence().known_gossip(C);
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[1].kind,
        Gossip::Government(GovernmentKind::Autocracy)
    );
    assert_eq!(messages[1].contact.source, Some(Source::Mission));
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
        ready(w, city);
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
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, Command::EndTurn).unwrap();
    assert!(
        sim.state()
            .intelligence()
            .known_gossip(B)
            .iter()
            .any(|f| f.kind == Gossip::Power(city))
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
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::Rocketry.index());
            p.techs.insert(unlock.prereq_tech.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.strategic_stock[ResourceKind::Uranium.index()] = 2 * device.cost();
        });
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
            .known_gossip(B)
            .iter()
            .map(|r| r.kind)
            .collect::<Vec<_>>(),
        [Gossip::WeaponBuilt(1)]
    );
    assert!(sim.state().intelligence().known_gossip(C).is_empty());
}

#[test]
fn third_earned_promotion_checks_the_previous_unit_level_and_domain() {
    let r = stock_rules();
    for kind in [UnitKind::Warrior, UnitKind::Galley] {
        for level in [1, 2] {
            let (mut sim, id) = scenario(&[MAJOR; 2], |w| {
                let city = found(w, A, 2);
                ready(w, city);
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
            sim.execute(A, Command::EndTurn).unwrap();
            assert_eq!(
                sim.state()
                    .intelligence()
                    .known_gossip(B)
                    .iter()
                    .any(|f| f.kind == expected),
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
            sim.state().intelligence().known_gossip(observer)[0].kind,
            Gossip::ReligionFounded(rel)
        );
    }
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
        w.edit_player_facts(C, |facts| facts.era = Era::Industrial);
        for (city, kind) in [
            (a, UnitKind::Archer),
            (b, UnitKind::Archer),
            (c, UnitKind::Galley),
        ] {
            economy::complete_item(w, city, ProductionItem::Unit(kind));
        }
        w.edit_player(A, |player| player.set_current_tech(Some(TechKind::Mining)));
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
}
