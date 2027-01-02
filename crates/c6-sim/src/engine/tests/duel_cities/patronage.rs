//! Seed-one capitals with selected delegations and turn clocks.
use super::*;
use crate::state::{
    congress::{EmergencyKey, EmergencyKind, EmergencyReward, Entrant},
    quests::{Assignment, Quest},
};
use crate::{Command, ProgressionOrder, modifiers};
use c6_core::{ResourceKind, UnitKind};
use c6_rules::{Channel, GovernorKind::Amani, GovernorPromotion::*, TargetKind};

const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn activate(state: &GameState) -> Simulator {
    let run = |snapshot| {
        let mut sim = Simulator::from_snapshot(snapshot);
        sim.finish_activation(ROME);
        sim.advance_to_decisions().unwrap();
        assert_eq!(sim.state().active_player(), CHINA);
        sim
    };
    let live = run(state.clone());
    let resumed = run(serde_json::from_slice(&serde_json::to_vec(state).unwrap()).unwrap());
    assert_eq!(live.state(), resumed.state());
    live
}

fn stage(w: &mut WorldMut<'_>, minor: PlayerId) -> CityId {
    let city = capital(w.state(), minor);
    w.set_met(CHINA, minor);
    w.set_met(ROME, minor);
    w.set_governor_titles(CHINA, 4);
    w.appoint_governor(CHINA, Amani);
    w.assign_governor(CHINA, Amani, city);
    for _ in 1..Amani.turns_to_establish() {
        w.advance_governors(CHINA);
    }
    city
}

#[test]
fn visiting_informants_protect_the_host_once_and_only_after_establishment() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = stage(&mut w, BOLOGNA);
    let defense = |s: &GameState| {
        modifiers::Evaluation::for_city(s, city).sum_i32(TargetKind::City, Channel::SpyDefense)
    };
    let base = defense(w.state());
    w.set_governor_titles(ROME, 3);
    w.appoint_governor(ROME, Amani);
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
    assert!(w.advance_governors(CHINA));
    assert_eq!(defense(w.state()), base + 3);
    for _ in 0..Amani.turns_to_establish() {
        w.advance_governors(ROME);
    }
    assert_eq!(defense(w.state()), base + 3);
    w.unassign_governor(CHINA, city);
    assert_eq!(defense(w.state()), base + 3);
    w.unassign_governor(ROME, city);
    assert_eq!(defense(w.state()), base);
}

#[test]
fn messenger_ties_and_puppeteer_passes_the_incumbent_before_production() {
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
        w.set_gold(ROME, 1_000_000);
        let cost = diplomacy::levy::cost(w.state(), ROME, minor).unwrap();
        diplomacy::levy::apply(&mut w, ROME, minor, cost);
        w.set_free_luxuries(
            minor,
            vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)],
        );
        w.add_emergency_reward(EmergencyReward {
            source_city: None,
            key: EmergencyKey {
                kind: EmergencyKind::CityState,
                target: ROME,
            },
            members: vec![Entrant {
                player: CHINA,
                score: 1,
            }],
            success: true,
        });
        // The staged capitals and the Roman levy are already on the
        // map before loading the start-of-turn checkpoint.
        visibility::refresh_all(&mut w);
        let gold = |s: &GameState| diplomacy::congress::emergency::hostile::envoy_gold(s, CHINA);
        assert_eq!(gold(w.state()), 100);
        let before = economy::treasury::budget(w.state(), CHINA, |_, _| {}).gold;
        let mut sim = activate(w.state());
        let s = sim.state();
        assert_eq!(s.diplomacy().get(CHINA, minor).envoys_sent, 1);
        assert_eq!(s.effective_envoys(CHINA, minor), 6);
        assert_eq!(s.suzerain(minor), Some(CHINA));
        assert!(s.diplomacy().levies().is_empty());
        assert_eq!(s.cities().get(home).unwrap().luxury_amenities, 2);
        assert_eq!(gold(s), 600);
        assert!(economy::treasury::budget(s, CHINA, |_, _| {}).gold.net() > before.net());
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
fn train_quest_imports_are_live_for_growth_in_the_completing_city() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = capital(w.state(), CHINA);
    w.set_met(CHINA, MOHENJO);
    w.add_envoys(CHINA, MOHENJO, 2);
    w.assign_quest(Assignment {
        actor: CHINA,
        minor: MOHENJO,
        objective: Quest::TrainUnit(UnitKind::Warrior),
    });
    economy::queue::place_request(
        &mut w,
        home,
        ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Warrior),
            cost: 4000,
            progress: 3999,
            fraction: 0,
        },
        crate::state::QueuePlacement::Replace(0),
        None,
    );
    let food = |s: &GameState| {
        let sim = activate(s);
        let s = sim.state();
        assert_eq!(s.suzerain(MOHENJO), Some(CHINA));
        assert_eq!(s.quest(CHINA, MOHENJO), None);
        let c = s.cities().get(home).unwrap();
        (c.food_stored, c.food_fraction)
    };
    let base = food(w.state());
    w.set_free_luxuries(
        MOHENJO,
        vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)],
    );
    assert!(food(w.state()) > base);
}

#[test]
fn losing_a_city_state_only_makes_peace_if_amanis_departure_costs_the_lead() {
    for (sent, peace) in [(3, true), (4, false)] {
        let mut s = duel();
        let mut context = SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let city = stage(&mut w, BOLOGNA);
        w.add_envoys(ROME, BOLOGNA, 3);
        w.add_envoys(CHINA, BOLOGNA, sent);
        w.advance_governors(CHINA);
        assert_eq!(w.state().suzerain(BOLOGNA), Some(CHINA));
        w.set_met(ROME, CHINA);
        w.set_war(ROME, CHINA, true);
        diplomacy::war::align_minors(&mut w);
        assert!(w.state().is_at_war(BOLOGNA, ROME));

        lifecycle::losing_city(&mut w, city);
        assert!(!w.state().is_at_war(BOLOGNA, ROME));
        // Only a real peace before defeat satisfies the envoy requirement.
        assert_eq!(w.state().diplomacy().city_state_peace(ROME, BOLOGNA), peace);
    }
}

#[test]
fn inherited_peace_and_reversal_are_reported_once_per_token_after_restore() {
    use crate::DiplomacyOrder;
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(CHINA);
    w.set_met(CHINA, BOLOGNA);
    w.set_met(ROME, BOLOGNA);
    w.set_met(ROME, CHINA);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.add_envoys(CHINA, BOLOGNA, 2);
    w.set_envoys_available(CHINA, 2);
    w.set_gold(ROME, 1_000_000);
    let plot = w
        .state()
        .cities()
        .get(capital(w.state(), BOLOGNA))
        .unwrap()
        .plot;
    spawn_unit(&mut w, BOLOGNA, UnitKind::Warrior, plot, None);
    let cost = diplomacy::levy::cost(w.state(), ROME, BOLOGNA).unwrap();
    diplomacy::levy::apply(&mut w, ROME, BOLOGNA, cost);
    w.set_war(ROME, CHINA, true);
    diplomacy::war::align_minors(&mut w);
    visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(s);
    for at_war in [false, true] {
        let send = |sim: &mut Simulator| {
            sim.execute(
                CHINA,
                Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                    city_state: BOLOGNA,
                }),
            )
            .unwrap()
        };
        let mut replay = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        send(&mut sim);
        send(&mut replay);
        assert_eq!(sim.state(), replay.state());
        assert_eq!(sim.state().is_at_war(ROME, BOLOGNA), at_war);
        assert!(!sim.state().is_at_war(CHINA, BOLOGNA));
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
    w.set_free_luxuries(
        MOHENJO,
        vec![(ResourceKind::Toys, 1), (ResourceKind::Jeans, 1)],
    );
    w.add_envoys(CHINA, MOHENJO, 1);
    w.add_envoys(ROME, MOHENJO, 3);
    w.promote_governor(CHINA, Affluence);
    w.advance_governors(CHINA);
    assert_eq!(w.state().suzerain(MOHENJO), None);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 2);
    w.appoint_governor(CHINA, Amani);
    diplomacy::loyalty::apply_assign_governor(&mut w, CHINA, Amani, home);
    assert_eq!(w.state().cities().get(home).unwrap().luxury_amenities, 0);
    w.appoint_governor(CHINA, Amani);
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
