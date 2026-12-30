//! The README duel with late production and research staged on its starting plots.
use super::*;
use c6_core::{CivicKind, DistrictKind, PolicyKind, TechKind, UnitKind};
use c6_rules::{Alliance, Leader, SpyEffect};
use c6_sim::state::{
    ProductionOrder,
    diplomacy::{DiplomaticMission, Representation, Terms},
    espionage::{Loot, Spy},
    intelligence::{Gossip, Source},
};
const ZANZIBAR: PlayerId = PlayerId::new(3);

fn capital(s: &GameState, owner: PlayerId) -> CityId {
    s.players().get(owner).unwrap().capital
}

fn setup() -> GameState {
    let mut state = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let r = stock_rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for owner in [A, B, C, ZANZIBAR] {
        let unit = w
            .state()
            .units()
            .iter()
            .find_map(|(id, u)| (u.owner == owner && u.kind == UnitKind::Settler).then_some(id))
            .unwrap();
        let site = lifecycle::can_found_city(r, w.state(), owner, unit).unwrap();
        let city = lifecycle::apply_found_city(&mut w, owner, unit, site, String::new());
        for actor in [A, B] {
            if actor != owner {
                w.set_met(actor, owner);
                w.update_player_sight(actor, |p, _, _| {
                    p.discovered.insert(site.index());
                });
            }
        }
        if owner == C || owner == ZANZIBAR {
            continue;
        }
        w.edit_city(city, |c| {
            c.queue.push(ProductionOrder {
                item: ProductionItem::Unit(UnitKind::Spy),
                cost: 22500,
                progress: 0,
                fraction: 0,
            })
        });
        w.edit_player_facts(owner, |p| {
            for civic in r.civics.iter().filter(|c| c.grants_spy).take(2) {
                p.civics.insert(civic.kind.index());
            }
            p.civics.insert(CivicKind::CivilService.index());
            p.civics.insert(CivicKind::CodeOfLaws.index());
        });
        w.edit_player(owner, |p| {
            p.active_policies_mut()
                .extend([PolicyKind::Discipline, PolicyKind::UrbanPlanning]);
            p.set_current_tech(Some(TechKind::Rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
            p.set_gold(100000);
        });
        economy::complete_item(&mut w, city, ProductionItem::Unit(UnitKind::Spy));
    }
    c6_sim::visibility::refresh_all(&mut w);
    state
}

fn restore(state: &GameState) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(state).unwrap()).unwrap())
}
fn view(sim: &Simulator, player: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, player).unwrap()
}
fn agent(sim: &Simulator, player: PlayerId) -> Spy {
    view(sim, player).player().espionage.spies[0].unwrap()
}
fn dispatch(s: &mut Simulator, owner: PlayerId, host: PlayerId) {
    let city = capital(s.state(), host);
    s.execute(owner, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
}
fn until(s: &mut Simulator, turn: u32, player: PlayerId) {
    while (s.state().turn(), s.state().active_player()) != (turn, player) {
        assert!(s.state().turn() <= turn);
        let actor = s.state().active_player();
        s.execute(actor, Command::EndTurn).unwrap();
    }
}

#[test]
fn two_listeners_replay_live_strength_observed_contacts_and_master_promotion_gossip() {
    use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
    let r = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (owner, target) in [(A, B), (B, A)] {
        w.edit_player_facts(owner, |facts| {
            facts.techs.insert(TechKind::Printing.index())
        });
        w.set_representation(
            owner,
            target,
            Representation::Present(DiplomaticMission::Embassy),
        );
    }
    let promotion = |effect| {
        r.promotions
            .iter()
            .find(|p| p.spy == Some(effect))
            .unwrap()
            .kind
    };
    let third = promotion(SpyEffect::Escape(4));
    w.edit_spies(A, |agents| {
        let spy = agents[0].as_mut().unwrap();
        spy.rank = 2;
        for effect in [SpyEffect::GlobalDefense(1), SpyEffect::GlobalOffense(1)] {
            spy.promotions.insert(promotion(effect).index());
        }
        spy.choices.insert(third.index());
    });
    let mut s = restore(&state);
    dispatch(&mut s, A, B);
    until(&mut s, 1, B);
    dispatch(&mut s, B, A);
    until(&mut s, 8, A);
    let strength = |s: &Simulator, owner: PlayerId, enemy: PlayerId| {
        let warrior = |player| {
            s.state()
                .units()
                .iter()
                .find(|(_, u)| u.owner == player && u.kind == UnitKind::Warrior)
                .unwrap()
        };
        let (unit, u) = warrior(owner);
        let (other, v) = warrior(enemy);
        evaluate_unit_strength(
            s.world(),
            unit,
            true,
            AttackMode::Melee,
            Some(CombatTarget::Unit(other)),
            u.plot,
            v.plot,
        )
    };
    let base = strength(&s, A, B);
    s.execute(A, operate(Mission::ListeningPost)).unwrap();
    assert_eq!(strength(&s, A, B), base + 6);
    assert_eq!(s.world().intelligence().contact(A, B).unwrap().level, 2);
    assert_eq!(
        view(&s, A)
            .has_met(B)
            .then(|| c6_sim::diplomacy::intelligence::sources(s.rules(), s.state(), A, B).level()),
        Some(4)
    );
    until(&mut s, 8, B);
    s.execute(B, operate(Mission::ListeningPost)).unwrap();
    assert_eq!(strength(&s, A, B), base + 3);
    assert_eq!(s.world().intelligence().contact(B, A).unwrap().level, 2);
    let mut replay = restore(s.state());
    for game in [&mut s, &mut replay] {
        until(game, 16, A);
        assert_eq!(
            view(game, A)
                .has_met(B)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    game.rules(),
                    game.state(),
                    A,
                    B
                )
                .level()),
            Some(2)
        );
        let contact = game.world().intelligence().contact(A, B).unwrap();
        assert_eq!(
            (contact.level, contact.source, contact.citizen),
            (4, Some(Source::SeniorSpy), agent(game, A).citizen)
        );
        let observer = game.world().intelligence().contact(B, A).unwrap();
        assert_eq!(
            (observer.level, observer.source),
            (3, Some(Source::ListeningPost))
        );
        assert_eq!(view(game, A).player().espionage.missions().len(), 1);
        assert!(view(game, B).player().espionage.missions().is_empty());
        game.execute(
            A,
            Command::Espionage(Order::Promote {
                spy: 0,
                promotion: third,
            }),
        )
        .unwrap();
        until(game, 16, B);
        assert_eq!(
            view(game, B)
                .has_met(A)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    game.rules(),
                    game.state(),
                    B,
                    A
                )
                .level()),
            Some(2)
        );
        assert_eq!(view(game, B).player().espionage.missions()[0].target, A);
        let reports = game.state().intelligence().known_gossip(B);
        assert!(reports.iter().any(
            |n| n.kind == Gossip::LandPromotion(UnitKind::Spy, third) && n.contact == observer
        ));
        assert_eq!(view(game, A).player().espionage.missions()[0].level, 3);
        until(game, 17, A);
        assert_eq!(game.world().intelligence().contact(B, A).unwrap().level, 2);
        assert_eq!(game.world().intelligence().contact(A, B).unwrap().level, 2);
    }
    assert!(s.state() == replay.state());
}

#[test]
fn alliance_expels_agents_immediately_preserving_last_observation_until_deactivation() {
    use c6_sim::diplomacy::deals::Order::{Accept, Offer};
    let mut state = setup();
    super::super::pacts::agreement(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        A,
        B,
        None,
    );
    let mut s = restore(&state);
    dispatch(&mut s, A, B);
    until(&mut s, 1, B);
    dispatch(&mut s, B, A);
    until(&mut s, 8, A);
    s.execute(A, operate(Mission::ListeningPost)).unwrap();
    s.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                alliance: Some(Alliance::Economic),
                ..Default::default()
            },
        }),
    )
    .unwrap();
    until(&mut s, 8, B);
    s.execute(B, operate(Mission::GainSources)).unwrap();
    s.execute(B, Command::Deal(Accept { from: A })).unwrap();
    for (owner, host) in [(A, B), (B, A)] {
        assert_eq!(
            view(&s, owner).player().espionage.intel()[0].kind,
            c6_sim::state::espionage::SpyFact::Fled {
                citizen: agent(&s, owner).citizen,
                alliance: true
            }
        );
        let station = agent(&s, owner).station.unwrap();
        assert_eq!(station.city, capital(s.state(), owner));
        assert!(station.assignment.is_none());
        assert_eq!(
            view(&s, owner)
                .has_met(host)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    s.rules(),
                    s.state(),
                    owner,
                    host
                ))
                .unwrap()
                .sources()
                .collect::<Vec<_>>(),
            [Source::Alliance]
        );
        assert!(view(&s, owner).player().espionage.missions().is_empty());
    }
    assert_eq!(
        s.world().intelligence().contact(A, B).unwrap().source,
        Some(Source::ListeningPost)
    );
    until(&mut s, 9, B);
    assert_eq!(
        s.world().intelligence().contact(A, B).unwrap().source,
        Some(Source::Alliance)
    );
}

fn district(w: &mut WorldMut<'_>, kind: c6_core::DistrictKind) -> PlotId {
    let city = capital(w.state(), B);
    let b = w.state().board();
    let center = w.state().cities().get(city).unwrap().plot;
    let plot = b
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| {
            b.is_passable_land(p) && b.district(p).is_none() && b.natural_wonder(p).is_none()
        })
        .unwrap();
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
    plot
}

#[test]
fn peak_loot_survives_in_the_private_record_when_police_recover_it() {
    let mut state = setup();
    let plot = district(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        DistrictKind::CommercialHub,
    );
    let mut sim = restore(&state);
    dispatch(&mut sim, A, B);
    until(&mut sim, 7, A);
    sim.execute(A, operate(Mission::SiphonFunds)).unwrap();
    until(&mut sim, 14, A);
    let mut state = sim.snapshot();
    let amount = agent(&sim, A).station.unwrap().assignment.unwrap().siphon;
    assert!(amount > 0);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_gameplay_rng(
            (0..10000)
                .map(c6_core::StockRng::from_seed)
                .find(|&seed| {
                    let mut rng = seed;
                    (108..135).contains(&rng.below(216))
                        && rng.below(3) > 0
                        && (135..160).contains(&rng.below(216))
                })
                .unwrap(),
        );
    let sim = advance(state, 15);
    let pending = view(&sim, A).player().espionage.missions()[0];
    assert_eq!(
        (pending.initial, pending.loot, pending.plot, pending.level),
        (
            Outcome::SuccessMustEscape,
            Some(Loot::Gold(amount)),
            plot,
            1
        )
    );
    assert_eq!(pending.escape, None);
    for (route, result, level) in [
        (DistrictKind::CityCenter, Outcome::SuccessEscaped, 2),
        (DistrictKind::CommercialHub, Outcome::SuccessCaptured, 1),
    ] {
        let mut branch = restore(sim.state());
        branch
            .execute(A, Command::Espionage(Order::Escape { spy: 0, route }))
            .unwrap();
        assert_eq!(
            view(&branch, A).player().espionage.missions(),
            &[c6_sim::state::espionage::MissionRecord {
                escape: Some(result),
                level,
                ..pending
            }]
        );
        assert!(view(&branch, B).player().espionage.missions().is_empty());
        assert_eq!(branch.state().diplomacy().get(A, B).grievances, 0);
        let city = branch.state().cities().get(pending.city).unwrap();
        assert_eq!(city.siphoned_gold, if level == 2 { amount } else { 0 });
    }
}

#[test]
fn capture_cancels_the_post_and_revival_does_not_restore_city_sources() {
    let mut s = restore(&setup());
    let city = capital(s.state(), B);
    dispatch(&mut s, A, B);
    until(&mut s, 8, A);
    s.execute(A, operate(Mission::GainSources)).unwrap();
    until(&mut s, 16, A);
    assert_eq!(view(&s, A).player().espionage.sources_until(B, city), 40);
    assert!(view(&s, A).player().espionage.missions().is_empty());
    s.execute(A, operate(Mission::ListeningPost)).unwrap();
    until(&mut s, 24, A);
    let record = view(&s, A).player().espionage.missions()[0];
    s.execute(A, operate(Mission::ListeningPost)).unwrap();
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(city, A);
    w.mark_defeated(B);
    w.transfer_city(city, B);
    let s = restore(&state);
    assert_eq!(
        view(&s, A).player().espionage.intel()[0].kind,
        c6_sim::state::espionage::SpyFact::Fled {
            citizen: agent(&s, A).citizen,
            alliance: false
        }
    );
    assert_eq!(view(&s, A).player().espionage.missions(), &[record]);
    assert!(view(&s, B).player().espionage.missions().is_empty());
    assert_eq!(view(&s, A).player().espionage.sources_until(B, city), 0);
    assert_eq!(agent(&s, A).station.unwrap().city, capital(s.state(), A));
    assert_eq!(
        view(&s, A)
            .has_met(B)
            .then(|| c6_sim::diplomacy::intelligence::sources(s.rules(), s.state(), A, B).level()),
        Some(0)
    );
}

#[path = "duel_intelligence/unit_activation.rs"]
mod unit_activation;

#[path = "duel_intelligence/prisoners.rs"]
mod prisoners;

#[path = "duel_intelligence/assignment_orders.rs"]
mod assignment_orders;

#[path = "duel_intelligence/field_reports.rs"]
mod field_reports;
#[path = "duel_intelligence/network_reports.rs"]
mod network_reports;
