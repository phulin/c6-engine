//! Seed-one capitals with selected delegations and turn clocks.
use super::*;
use crate::state::{
    congress::{EmergencyKey, EmergencyKind, EmergencyReward, Entrant},
    quests::{Assignment, Quest},
};
use crate::{Command, GameEvent, ProgressionOrder, modifiers};
use c6_core::{ResourceKind, UnitKind};
use c6_rules::{Channel, GovernorKind::Amani, GovernorPromotion::*, TargetKind};

const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn activate(state: &GameState) -> (Simulator, Vec<GameEvent>) {
    let run = |snapshot| {
        let mut sim = Simulator::from_snapshot(snapshot).with_runtime_verification(true);
        let mut events = vec![];
        sim.finish_activation(ROME);
        events.extend(sim.runtime_mut().take_events());
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
        sim.runtime()
            .verify_navigation(sim.rules(), sim.state())
            .unwrap();
        assert_eq!(sim.state().active_player(), CHINA);
        (sim, events)
    };
    let live = run(state.clone());
    let resumed = run(serde_json::from_slice(&serde_json::to_vec(state).unwrap()).unwrap());
    assert_eq!(live.1, resumed.1);
    assert_eq!(live.0.state(), resumed.0.state());
    live
}

fn observe(w: &mut WorldMut<'_>, owner: PlayerId) {
    w.update_player_sight(owner, |p, b, _| {
        for i in 0..b.plot_count() {
            p.discovered.insert(i);
            p.visible.insert(i);
        }
    });
}

fn stage(w: &mut WorldMut<'_>, minor: PlayerId) -> CityId {
    let city = capital(w.state(), minor);
    w.set_met(CHINA, minor);
    w.set_met(ROME, minor);
    w.player_mut(CHINA).unwrap().set_governor_titles(4);
    w.assign_governor(CHINA, Amani, city);
    for _ in 1..Amani.turns_to_establish() {
        w.advance_governors(CHINA);
    }
    city
}

#[test]
fn visiting_informants_protect_the_host_once_and_only_after_establishment() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = stage(&mut w, BOLOGNA);
    let defense = |s: &GameState| {
        modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::SpyDefense,
            &modifiers::EvalContext::for_city(BOLOGNA, city),
        )
    };
    let base = defense(w.state());
    w.player_mut(ROME).unwrap().set_governor_titles(3);
    w.assign_governor(ROME, Amani, city);
    for actor in [CHINA, ROME] {
        for promotion in [Emissary, LocalInformants] {
            assert!(
                w.state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .can_promote_governor(promotion)
            );
            w.promote_governor(actor, promotion);
        }
    }
    assert_eq!(defense(w.state()), base);
    assert!(diplomacy::influence::advance(&mut w, CHINA));
    assert_eq!(defense(w.state()), base + 3);
    for _ in 0..Amani.turns_to_establish() {
        diplomacy::influence::advance(&mut w, ROME);
    }
    assert_eq!(defense(w.state()), base + 3);
    w.unassign_governor(CHINA, city);
    assert_eq!(defense(w.state()), base + 3);
    w.unassign_governor(ROME, city);
    assert_eq!(defense(w.state()), base);
}

#[test]
fn messenger_ties_and_puppeteer_passes_the_incumbent_before_production() {
    let r = stock_rules();
    for minor in [BOLOGNA, MOHENJO] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let city = stage(&mut w, minor);
        let home = capital(w.state(), CHINA);
        w.add_envoys(CHINA, minor, 1);
        w.add_envoys(ROME, minor, 3);
        for promotion in [Affluence, ForeignInvestor, Puppeteer] {
            w.promote_governor(CHINA, promotion);
        }
        let plot = w.state().cities().get(city).unwrap().plot;
        spawn_unit(&mut w, minor, UnitKind::Warrior, plot, None);
        w.player_mut(ROME).unwrap().set_gold(1_000_000);
        let cost = diplomacy::levy::cost(r, w.state(), ROME, minor).unwrap();
        diplomacy::levy::apply(&mut w, ROME, minor, cost);
        *w.player_mut(minor).unwrap().free_luxuries_mut() =
            vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)];
        w.edit_congress(|g| {
            g.emergency_rewards.push(EmergencyReward {
                key: EmergencyKey {
                    kind: EmergencyKind::CityState,
                    target: ROME,
                },
                members: vec![Entrant {
                    player: CHINA,
                    score: 1,
                }],
                success: true,
            })
        });
        // The staged capitals and the Roman levy are already on the
        // map before loading the start-of-turn checkpoint.
        visibility::refresh_all(&mut w);
        let gold = |s: &GameState| diplomacy::congress::emergency::hostile::envoy_gold(s, CHINA);
        assert_eq!(gold(w.state()), 100);
        let before = economy::treasury::budget(r, w.state(), CHINA, |_, _| {}).gold;
        let (mut sim, _) = activate(w.state());
        let s = sim.state();
        assert_eq!(s.diplomacy().get(CHINA, minor).envoys_sent, 1);
        assert_eq!(s.effective_envoys(CHINA, minor), 6);
        assert_eq!(s.suzerain(minor), Some(CHINA));
        assert!(s.diplomacy().levies().is_empty());
        assert_eq!(s.cities().get(home).unwrap().luxury_amenities, 2);
        assert_eq!(gold(s), 600);
        assert!(economy::treasury::budget(r, s, CHINA, |_, _| {}).gold.net() > before.net());
        let assign = |city| {
            Command::Progression(ProgressionOrder::AssignGovernor {
                governor: Amani,
                city,
            })
        };
        sim.execute(CHINA, assign(home)).unwrap();
        assert_eq!(sim.state().suzerain(minor), Some(ROME));
        assert_eq!(gold(sim.state()), 100);
        assert_eq!(sim.state().cities().get(home).unwrap().luxury_amenities, 0);
        sim.execute(CHINA, assign(city)).unwrap();
        assert_eq!(gold(sim.state()), 600);
        assert_eq!(sim.state().suzerain(minor), Some(CHINA));
        assert!(sim.state().diplomacy().levies().is_empty());
    }
}

#[test]
fn amani_forecast_uses_visible_imports_and_refuses_to_probe_a_new_patrons_survey() {
    let r = stock_rules();
    for minor in [MOHENJO, BOLOGNA] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let city = stage(&mut w, minor);
        let home = capital(w.state(), CHINA);
        // A previous delegation already paid for the border, so no new
        // randomized annexation is due at the third effective envoy.
        diplomacy::influence::grant(&mut w, ROME, minor, 3);
        w.remove_envoys(ROME, minor, 3);
        w.add_envoys(CHINA, minor, 1);
        let forecast = |s: &GameState| {
            economy::power::forecast(
                crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
                CHINA,
                None,
            )
        };
        assert!(forecast(w.state()).is_none());
        *w.player_mut(minor).unwrap().free_luxuries_mut() =
            vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)];
        assert!(forecast(w.state()).is_none());
        let live = w.state().clone();
        observe(&mut w, CHINA);
        let before = w.state().clone();
        let projection = forecast(w.state()).unwrap();
        assert_eq!(w.state(), &before);
        assert_eq!(projection.activation[0].before_production.city, home);
        let (sim, _) = activate(&live);
        let s = sim.state();
        assert_eq!(s.suzerain(minor), Some(CHINA));
        assert_eq!(s.cities().get(city).unwrap().owner, minor);
        assert_eq!(
            projection.cities[0],
            economy::power::CityPower::current(r, s, home).unwrap()
        );
        assert_eq!(
            projection.activation[0].housing,
            economy::city_housing(r, s, home)
        );
    }
}

#[test]
fn train_quest_imports_are_live_for_growth_in_the_completing_city() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    w.set_met(CHINA, MOHENJO);
    w.add_envoys(CHINA, MOHENJO, 2);
    w.edit_quests(|q| {
        q.assign(Assignment {
            actor: CHINA,
            minor: MOHENJO,
            objective: Quest::TrainUnit(UnitKind::Warrior),
        })
    });
    economy::queue::place_order(
        &mut w,
        home,
        ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Warrior),
            cost: 4000,
            progress: 3999,
            fraction: 0,
        },
        false,
    );
    let food = |s: &GameState| {
        let (sim, _) = activate(s);
        let s = sim.state();
        assert_eq!(s.suzerain(MOHENJO), Some(CHINA));
        assert_eq!(s.quest(CHINA, MOHENJO), None);
        let c = s.cities().get(home).unwrap();
        (c.food_stored, c.food_fraction)
    };
    let base = food(w.state());
    *w.player_mut(MOHENJO).unwrap().free_luxuries_mut() =
        vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)];
    assert!(food(w.state()) > base);
}

#[test]
fn inherited_peace_and_reversal_are_reported_once_per_token_after_restore() {
    use crate::DiplomacyOrder;
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(CHINA);
    w.set_met(CHINA, BOLOGNA);
    w.set_met(ROME, BOLOGNA);
    w.set_met(ROME, CHINA);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.add_envoys(CHINA, BOLOGNA, 2);
    w.player_mut(CHINA).unwrap().set_envoys_available(2);
    w.player_mut(ROME).unwrap().set_gold(1_000_000);
    let plot = w
        .state()
        .cities()
        .get(capital(w.state(), BOLOGNA))
        .unwrap()
        .plot;
    spawn_unit(&mut w, BOLOGNA, UnitKind::Warrior, plot, None);
    let cost = diplomacy::levy::cost(r, w.state(), ROME, BOLOGNA).unwrap();
    diplomacy::levy::apply(&mut w, ROME, BOLOGNA, cost);
    w.set_war(ROME, CHINA, true);
    diplomacy::war::align_minors(&mut w);
    visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for expected in [
        GameEvent::PeaceMade {
            a: BOLOGNA,
            b: CHINA,
        },
        GameEvent::WarDeclared {
            aggressor: BOLOGNA,
            target: ROME,
        },
    ] {
        let send = |sim: &mut Simulator| {
            sim.execute(
                CHINA,
                Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                    city_state: BOLOGNA,
                }),
            )
            .unwrap()
            .events
        };
        let mut replay = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        )
        .with_runtime_verification(true);
        let events = send(&mut sim);
        assert_eq!(send(&mut replay), events);
        assert_eq!(sim.state(), replay.state());
        assert_eq!(events.iter().filter(|e| **e == expected).count(), 1);
        assert!(sim.state().diplomacy().levies().is_empty());
    }
    assert!(sim.state().is_at_war(ROME, BOLOGNA));
    assert!(!sim.state().is_at_war(CHINA, BOLOGNA));
}

#[test]
fn inherited_war_retracts_affluence_without_erasing_the_defenders_real_envoy() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = stage(&mut w, MOHENJO);
    let home = capital(w.state(), CHINA);
    *w.player_mut(MOHENJO).unwrap().free_luxuries_mut() =
        vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)];
    w.add_envoys(CHINA, MOHENJO, 1);
    w.add_envoys(ROME, MOHENJO, 3);
    w.promote_governor(CHINA, Affluence);
    diplomacy::influence::advance(&mut w, CHINA);
    assert_eq!(w.state().suzerain(MOHENJO), None);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 2);
    diplomacy::loyalty::apply_assign_governor(&mut w, CHINA, Amani, home);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 0);
    diplomacy::loyalty::apply_assign_governor(&mut w, CHINA, Amani, city);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 2);
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    diplomacy::give_free_envoy(&mut w, ROME, MOHENJO);
    assert!(w.state().is_at_war(CHINA, MOHENJO));
    assert_eq!(w.state().effective_envoys(CHINA, MOHENJO), 1);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 0);
    assert!(diplomacy::loyalty::can_assign_governor(w.state(), CHINA, Amani, city).is_err());
    assert!(
        w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .governor_at(city)
            .is_none()
    );
}
