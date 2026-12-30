use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind};
#[path = "reports.rs"]
mod reports;
use crate::pacts::reload;
use crate::*;
use c6_rules::Leader;
use c6_sim::DiplomacyOrder as Order;
use c6_sim::state::{
    diplomacy::{DiplomaticMission as Mission, Representation},
    intelligence::{Gossip, Source},
};
const MAJOR: PlayerKind = PlayerKind::Major;
fn setup(custom: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    scenario(&[MAJOR; 3], |w| {
        for (id, x) in [(A, 1), (B, 10), (C, 21)] {
            spawn(w, id, UnitKind::Settler, x);
            w.player_mut(id).unwrap().set_gold(100000);
        }
        w.set_met(A, B);
        w.set_met(B, C);
        custom(w);
    })
    .0
}
fn view(s: &Simulator, p: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(s, p).unwrap()
}
#[test]
fn snapshot_is_private_and_unmet_participants_stay_redacted_after_meeting() {
    let mut sim = setup(|w| {
        w.player_mut(A).unwrap().leader = Some(Leader::Catherine);
    });
    assert!(sim.world().intelligence().contact(A, B).is_none());
    assert!(
        view(&sim, A)
            .has_met(C)
            .then(|| c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, C))
            .is_none()
    );
    let mut rng = sim.state().rng().gameplay;
    let n = rng.below(22);
    sim.execute(A, Command::EndTurn).unwrap();
    let contact = sim.world().intelligence().contact(A, B).unwrap();
    assert_eq!(contact.level, 1);
    assert_eq!(contact.source, Some(Source::Trait));
    assert_eq!(
        u32::from(contact.citizen.unwrap().0),
        if n < 12 { n + 10 } else { n + 20 }
    );
    assert!(sim.world().intelligence().contact(B, A).is_none());
    sim.execute(B, Command::Diplomacy(Order::Denounce { target: C }))
        .unwrap();
    let news = sim.state().intelligence().reports(A)[0];
    assert_eq!(
        (news.kind, news.subject, news.other),
        (Gossip::Denounced, Some(B), None)
    );
    assert_eq!(news.contact, contact);
    for p in [B, C] {
        assert!(sim.state().intelligence().reports(p).is_empty());
    }
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup()).set_met(A, C);
}

#[test]
fn reported_levels_lag_live_combat_and_zero_access_still_receives_war_news() {
    let mut sim = setup(|_| {});
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.world().intelligence().contact(A, B).unwrap().level, 0);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    let mut sim = Simulator::from_snapshot(s);
    assert_eq!(
        view(&sim, A)
            .has_met(B)
            .then(
                || c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, B).level()
            ),
        Some(1)
    );
    sim.execute(B, Command::Diplomacy(Order::Denounce { target: C }))
        .unwrap();
    assert!(sim.state().intelligence().reports(A).is_empty());
    sim.execute(B, Command::Diplomacy(Order::DeclareWar { target: C }))
        .unwrap();
    let news = sim.state().intelligence().reports(A);
    assert_eq!(news.len(), 1);
    assert_eq!(
        (news[0].kind, news[0].subject, news[0].other),
        (Gossip::DeclaredWar, Some(B), None)
    );
    let mut sim = reload(&sim, B, 1);
    sim.execute(B, Command::EndTurn).unwrap();
    let news = sim.state().intelligence().reports(A);
    assert_eq!(news.len(), 2);
    assert_eq!(
        (news[1].kind, news[1].subject, news[1].other),
        (Gossip::ReceivedWar, None, Some(B))
    );
    assert_eq!(news[1].contact.level, 0);
}

#[test]
fn filtered_gossip_uses_the_stronger_contact_and_only_one_item_survives_reload() {
    use c6_sim::diplomacy::deals::Order as Deal;
    let mut sim = setup(|w| {
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        w.player_mut(B)
            .unwrap()
            .civics
            .insert(CivicKind::DiplomaticService.index());
        w.set_met(A, C);
        w.set_representation(A, B, Representation::Present(Mission::Delegation));
    });
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(
        sim.world().intelligence().contact(A, B).unwrap().source,
        Some(Source::Mission)
    );
    sim.execute(
        B,
        Command::Diplomacy(Order::OfferMission {
            target: C,
            mission: Mission::Embassy,
        }),
    )
    .unwrap();
    let terms = c6_sim::state::diplomacy::Terms {
        give: c6_sim::state::diplomacy::Payment {
            gold: 10,
            ..Default::default()
        },
        ..Default::default()
    };
    sim.execute(B, Command::Deal(Deal::Offer { to: C, terms }))
        .unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    sim.execute(C, Command::Deal(Deal::Accept { from: B }))
        .unwrap();
    sim.execute(
        C,
        Command::Diplomacy(Order::AnswerMission {
            sender: B,
            accept: true,
        }),
    )
    .unwrap();
    assert!(sim.state().intelligence().reports(A).is_empty());
    let mut sim = reload(&sim, C, 1);
    sim.execute(C, Command::EndTurn).unwrap();
    let news = sim.state().intelligence().reports(A);
    assert_eq!(news.len(), 1);
    assert_eq!(
        (news[0].kind, news[0].subject, news[0].other),
        (Gossip::Embassy, Some(C), Some(B))
    );
    assert_eq!(news[0].contact.source, Some(Source::Printing));
}

#[test]
fn spy_sources_keep_priority_above_the_cap_and_reuse_the_trained_agent() {
    use c6_sim::state::espionage::{Assignment, Mission as Operation, Station};
    let (mut sim, city) = crate::espionage::training();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(A).unwrap().leader = Some(Leader::Catherine);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    w.set_representation(A, B, Representation::Present(Mission::Embassy));
    w.edit_spies(A, |spies| {
        let spy = spies[0].as_mut().unwrap();
        spy.rank = 2;
        spy.station = Some(Station {
            city,
            owner: B,
            assignment: Some(Assignment {
                mission: Operation::ListeningPost,
                completes: 20,
                siphon: 0,
            }),
        });
    });
    sim = Simulator::from_snapshot(s);
    let v = view(&sim, A);
    let sources = v
        .has_met(B)
        .then(|| c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, B))
        .unwrap();
    assert_eq!(sources.level(), 4);
    assert_eq!(
        sources.sources().collect::<Vec<_>>(),
        [
            Source::Printing,
            Source::Mission,
            Source::Trait,
            Source::ListeningPost,
            Source::SeniorSpy
        ]
    );
    let spy = v.player().espionage.spies[0].unwrap().citizen.unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = w.state().players().get(A).unwrap().capital;
    w.edit_city(home, |c| {
        c.queue.push(c6_sim::state::ProductionOrder {
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
            cost: 4000,
            progress: 0,
            fraction: 0,
        })
    });
    w.player_mut(A)
        .unwrap()
        .set_current_tech(Some(TechKind::Archery));
    w.player_mut(A)
        .unwrap()
        .set_current_civic(Some(CivicKind::Craftsmanship));
    sim = Simulator::from_snapshot(state);
    sim.execute(A, Command::EndTurn).unwrap();
    let saved = sim.world().intelligence().contact(A, B).unwrap();
    assert_eq!(saved.source, Some(Source::SeniorSpy));
    assert_eq!(saved.citizen, Some(spy));
    assert_eq!(sim.state().intelligence().usage(A).iter().sum::<u32>(), 1);
}

#[test]
fn spy_promotions_require_the_right_class_and_rank_and_modify_detection() {
    use c6_sim::espionage::{Order as SpyOrder, Outcome};
    use c6_sim::state::{
        ProductionItem,
        espionage::{Assignment, Mission as Operation, Spy, Station},
    };
    let r = stock_rules();
    let demolition = r
        .promotions
        .iter()
        .find(|d| d.key == "spy_demolitions")
        .unwrap()
        .kind;
    let wrong = r
        .promotions
        .iter()
        .find(|d| d.unit_class == c6_rules::UnitClass::Apostle)
        .unwrap()
        .kind;
    let order = |promotion| SpyOrder::Promote { spy: 0, promotion };
    let mut sim = setup(|w| {
        w.set_met(A, C);
        w.player_mut(A).unwrap().leader = Some(Leader::Catherine);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        w.set_representation(A, B, Representation::Present(Mission::Embassy));
        let city = found(w, B, 12);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: c6_core::DistrictKind::IndustrialZone,
                plot: plot(13),
            },
        );
        w.add_city_building(city, BuildingKind::Workshop);
        w.edit_city(city, |c| {
            c.building_plots.push((BuildingKind::Workshop, plot(13)))
        });
        w.edit_spies(C, |spies| {
            let mut spy = Spy::default();
            spy.choices.insert(wrong.index());
            spy.choices.insert(demolition.index());
            spies.push(Some(spy));
        });
    });
    sim.execute(A, Command::EndTurn).unwrap();
    let mut sim = reload(&sim, C, 1);
    assert_eq!(
        sim.rules()
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(|&promotion| view(&sim, C)
                .can_order_spy(c6_sim::espionage::Order::Promote { spy: 0, promotion }))
            .collect::<Vec<_>>(),
        [demolition]
    );
    assert!(sim.execute(C, Command::Espionage(order(wrong))).is_err());
    let mut cap = sim.snapshot();
    cap.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_spies(C, |s| s[0].as_mut().unwrap().rank = 3);
    // ESPIONAGE_MAX_LEVEL gates new mission awards in LevelUpSpy. An
    // external XP grant can still supply a valid offer at this rank.
    for (trained, rank) in [(false, 1), (true, 1), (true, 3)] {
        let mut branch = reload(&sim, C, 1);
        if trained {
            branch
                .execute(C, Command::Espionage(order(demolition)))
                .unwrap();
        }
        let mut state = branch.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let city = w.state().players().get(B).unwrap().capital;
        w.edit_spies(C, |spies| {
            let spy = spies[0].as_mut().unwrap();
            spy.rank = rank;
            spy.choices = Default::default();
            spy.station = Some(Station {
                owner: B,
                city,
                assignment: Some(Assignment {
                    mission: Operation::SabotageProduction,
                    completes: 1,
                    siphon: 0,
                }),
            });
        });
        *w.gameplay_rng() = crate::espionage::roll_seed(108..135);
        w.runtime_mut().collect_notices_for(C);
        c6_sim::espionage::settle(&mut w, C);
        let events = w.runtime_mut().take_notices();
        if trained {
            let spy = w.state().players().get(C).unwrap().espionage.spies[0].unwrap();
            assert_eq!(spy.choices.count(), if rank == 3 { 0 } else { 3 });
            assert!(matches!(
                events.first(),
                Some(Notice::SpyMissionResolved {
                    outcome: Outcome::Success,
                    ..
                })
            ));
        } else {
            assert!(matches!(
                events.first(),
                Some(Notice::SpyEscapeRequired { success: true, .. })
            ));
        }
        let mut result = reload(&Simulator::from_snapshot(state), A, 1);
        result.execute(A, Command::EndTurn).unwrap();
        let reports = result.state().intelligence().reports(A);
        let news = reports
            .iter()
            .find(|m| m.kind == Gossip::SabotageProduction)
            .unwrap();
        assert_eq!(news.subject, Some(B));
        assert_eq!(news.other, (!trained).then_some(C));
    }
}

#[test]
fn unchanged_sources_skip_draws_and_lost_contact_levels_reuse_the_least_named_pool() {
    let mut sim = setup(|w| {
        w.set_representation(A, B, Representation::Present(Mission::Delegation));
    });
    let mut rng = sim.state().rng().gameplay;
    let first = rng.below(40) as usize;
    sim.execute(A, Command::EndTurn).unwrap();
    let old = sim.world().intelligence().contact(A, B).unwrap();
    assert_eq!(old.citizen.unwrap().0 as usize, first);
    let mut sim = reload(&sim, A, 2);
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.world().intelligence().contact(A, B).unwrap(), old);
    assert_eq!(sim.state().intelligence().usage(A).iter().sum::<u32>(), 1);
    let mut state = reload(&sim, A, 3).snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_representation(A, B, Representation::None);
    let mut rng = state.rng().gameplay;
    let index = rng.below(39) as usize;
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, Command::EndTurn).unwrap();
    let contact = sim.world().intelligence().contact(A, B).unwrap();
    assert_eq!(
        (contact.level, contact.source, contact.citizen),
        (0, None, None)
    );
    let usage = sim.state().intelligence().usage(A);
    assert_eq!(usage.iter().sum::<u32>(), 2);
    assert_eq!(usage[index + usize::from(index >= first)], 1);
}
