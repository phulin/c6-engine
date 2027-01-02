//! Signal order on the default Duel, including saves at city decisions.
use super::*;
use crate::diplomacy::loyalty::Rebellion;
use crate::lifecycle::ownership;
use crate::state::{PendingCapture, VictoryKind};
use crate::{
    CityOrder, CombatOrder, Command,
    progression::{culture, religion},
};
use c6_core::ReligionId;
use c6_core::{BeliefId, UnitKind};

const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn checkpoint(s: &GameState) -> Simulator {
    let state = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state)
}

fn faith(w: &mut WorldMut<'_>, founder: PlayerId) -> ReligionId {
    w.insert_religion(crate::state::Religion {
        id: ReligionId::NONE,
        founder,
        holy_city: capital(w.state(), founder),
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    })
}

fn visitors(w: &mut WorldMut<'_>, host: PlayerId, source: PlayerId) {
    w.set_met(host, source);
    w.set_tourism_flow_visitors(host, source, 2);
}

#[test]
fn capture_checks_capitals_before_conversion_and_leaves_tourism_for_activation() {
    for (take_capital, population, expected) in [
        (true, 4, Some((ROME, VictoryKind::Domination))),
        (false, 4, Some((CHINA, VictoryKind::Religion))),
        (false, 1, None),
    ] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let rome = capital(w.state(), ROME);
        let beijing = capital(w.state(), CHINA);
        let second = capital(w.state(), BOLOGNA);
        ownership::transfer(&mut w, second, CHINA, 100);
        let extra = capital(w.state(), MOHENJO);
        ownership::transfer(&mut w, extra, ROME, 100);
        w.set_human_difficulty(ROME, Some(c6_rules::Difficulty::Prince));
        let city = if take_capital { beijing } else { second };
        let religion = faith(&mut w, CHINA);
        w.found_city_religion(rome, religion);
        w.set_city_hp(city, 1);
        w.set_city_population(city, population);
        w.found_city_religion(city, religion);
        visitors(&mut w, ROME, CHINA);
        w.set_war(ROME, CHINA, true);
        assert!(religion::evaluate_religious_victory(w.state()).is_none());
        assert_eq!(
            culture::evaluate_culture_victory(w.state()).unwrap().winner,
            ROME
        );
        let plot = w.state().cities().get(city).unwrap().plot;
        let b = w.state().board();
        let from = b
            .geometry()
            .neighborhood(plot, 1)
            .find(|&p| {
                p != plot
                    && b.is_passable_land(p)
                    && !w.state().units().iter().any(|(_, u)| u.plot == p)
            })
            .unwrap();
        let attacker = spawn_unit(&mut w, ROME, UnitKind::Warrior, from, None);
        visibility::refresh_all(&mut w);
        let mut sim = checkpoint(w.state());
        sim.execute(
            ROME,
            Command::Combat(CombatOrder::Attack {
                attacker,
                plot,
                mode: AttackMode::Melee,
            }),
        )
        .unwrap();
        let s = sim.state();
        assert_eq!(s.pending_capture().unwrap().city, city);
        assert_eq!(
            religion::evaluate_religious_victory(s).unwrap().winner,
            CHINA
        );
        assert_eq!(s.pending_victory().map(|v| (v.winner, v.kind)), expected);
        let mut resumed = checkpoint(s);
        let keep = Command::City(CityOrder::ResolveCapture {
            city,
            disposition: CaptureDisposition::Keep,
        });
        resumed.execute(ROME, keep.clone()).unwrap();
        sim.execute(ROME, keep).unwrap();
        assert_eq!(sim.state(), resumed.state());
        assert_eq!(
            resumed.state().victory().map(|v| (v.winner, v.kind)),
            expected
        );
        if expected.is_none() {
            assert_eq!(
                lifecycle::activation_victory(resumed.state(), CHINA)
                    .unwrap()
                    .kind,
                VictoryKind::Culture
            );
        }
    }
}

#[test]
fn final_capital_rebellion_destroys_the_old_seat_before_free_cities_take_possession() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(CHINA);
    visitors(&mut w, CHINA, ROME);
    w.set_war(ROME, CHINA, true);
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    assert_eq!(w.state().cities().get(city).unwrap().owner, free);
    assert!(!w.state().is_at_war(ROME, CHINA));
    let p = w.state().players().get(CHINA).unwrap();
    assert!(!p.alive && p.units.is_empty());
    let claim = w.state().pending_victory().unwrap();
    assert_eq!((claim.winner, claim.kind), (ROME, VictoryKind::Domination));
    assert!(lifecycle::reconcile_defeats(&mut w).is_empty());

    let mut sim = checkpoint(&s);

    sim.finish_action();

    assert_eq!(sim.state().victory(), Some(claim));
    let mut sim = checkpoint(sim.state());
    sim.execute(ROME, Command::OneMoreTurn).unwrap();
    assert_eq!(sim.state().active_player(), MOHENJO);

    assert_eq!(sim.state().victory(), Some(claim));
}

#[test]
fn liberation_only_reinstates_the_returning_teams_comparisons_across_repeated_losses() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = faith(&mut w, ROME);
    let b = faith(&mut w, CHINA);
    let rome = capital(w.state(), ROME);
    let beijing = capital(w.state(), CHINA);
    w.found_city_religion(rome, b);
    w.found_city_religion(beijing, a);
    visitors(&mut w, ROME, CHINA);
    visitors(&mut w, CHINA, ROME);
    for (city, lost, survivor) in [
        (beijing, CHINA, ROME),
        (rome, ROME, CHINA),
        (beijing, CHINA, ROME),
    ] {
        // Stage the city under a third party, then at the liberator's
        // decision, without replaying the preceding military campaign.
        let mut w = s.world_mut(&mut context);
        // Bologna holds the surviving major's original capital throughout
        // the liberation. Neither major has a Domination claim.
        let other = capital(w.state(), survivor);
        let substitute = capital(w.state(), BOLOGNA);
        w.transfer_city(other, BOLOGNA);
        w.transfer_city(substitute, survivor);
        ownership::transfer(&mut w, city, MOHENJO, 100);
        assert!(!w.state().players().get(lost).unwrap().alive);
        ownership::transfer(&mut w, city, survivor, 100);
        w.set_active_player(survivor);
        w.set_pending_capture(Some(PendingCapture {
            city,
            previous_owner: MOHENJO,
        }));
        let mut sim = checkpoint(w.state());
        sim.execute(
            survivor,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
        assert!(sim.state().victory().is_none());
        s = checkpoint(sim.state()).snapshot();
        let defense = crate::combat::evaluate_city_defense(&s, city);
        sim.world_mut()
            .remove_city_building(city, c6_core::BuildingKind::Palace);
        assert_eq!(
            defense - crate::combat::evaluate_city_defense(sim.state(), city),
            6
        );
        let mut w = s.world_mut(&mut context);
        w.transfer_city(other, survivor);
        w.transfer_city(substitute, BOLOGNA);
        assert!(s.players().get(lost).unwrap().alive);
        assert!(
            s.cities()
                .get(city)
                .unwrap()
                .has_building(c6_core::BuildingKind::Palace)
        );
        assert!(s.has_multiteam_requirements(lost));
        assert!(!s.has_multiteam_requirements(survivor));
        assert_eq!(culture::evaluate_culture_victory(&s).unwrap().winner, lost);
        assert_eq!(
            religion::evaluate_religious_victory(&s).unwrap().winner,
            lost
        );
        assert!(s.victory_priority(survivor) < s.victory_priority(lost));
    }
}

#[test]
fn disposing_of_the_only_city_hands_control_to_the_next_major_once() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let rome = capital(w.state(), ROME);
    let city = capital(w.state(), MOHENJO);
    ownership::transfer(&mut w, city, CHINA, 100);
    ownership::transfer(&mut w, city, ROME, 50);
    // Rome has lost its own capital, but Bologna's hold on it blocks Qin.
    ownership::transfer(&mut w, rome, BOLOGNA, 100);
    w.set_pending_capture(Some(PendingCapture {
        city,
        previous_owner: CHINA,
    }));
    assert!(!w.state().players().get(MOHENJO).unwrap().alive);
    for disposition in [CaptureDisposition::Raze, CaptureDisposition::Liberate] {
        let mut sim = checkpoint(&s);
        sim.execute(
            ROME,
            Command::City(CityOrder::ResolveCapture { city, disposition }),
        )
        .unwrap();

        assert_eq!(sim.state().active_player(), CHINA);
        assert!(sim.state().victory().is_none() && sim.state().pending_capture().is_none());
        let restored = disposition == CaptureDisposition::Liberate;
        assert_eq!(sim.state().players().get(MOHENJO).unwrap().alive, restored);
        assert_eq!(
            sim.state().cities().get(city).map(|c| c.owner),
            restored.then_some(MOHENJO)
        );
        assert!(sim.obligations(ROME).is_empty());
    }
}

#[test]
fn free_city_reinforcement_exhausts_only_the_new_recruit() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    w.set_active_player(free);
    let mut f = w
        .state()
        .cities()
        .get(city)
        .unwrap()
        .identity
        .independent
        .clone()
        .unwrap();
    f.recruits[..3].fill(Some(UnitKind::Horseman));
    w.set_city_independent(city, Some(f));
    for _ in 0..5 {
        lifecycle::free_cities::activate(&mut w, free);
    }
    let c = w.state().cities().get(city).unwrap();
    let roster = &c.identity.independent.as_ref().unwrap().roster;
    assert_eq!(roster.len(), 3);
    let units = w.state().units();
    for &guard in &roster[..2] {
        assert!(!units.get(guard).unwrap().movement.is_zero());
    }
    let recruit = units.get(roster[2]).unwrap();
    assert_eq!(recruit.kind, UnitKind::Horseman);
    assert!(!recruit.movement_start.is_zero());
    assert!(recruit.movement.is_zero());
    assert!(recruit.has_moved);
}

#[test]
fn mvemba_recognizes_a_religion_in_one_city_and_saladin_penalizes_a_rival_founder() {
    use c6_rules::modifier::opinion::Opinion::*;
    let mut s = duel();
    let mut rt = SimRuntime::setup();
    let mut w = s.world_mut(&mut rt);
    w.set_leader(CHINA, Some(Leader::Mvemba));
    w.set_leader(ROME, Some(Leader::Saladin));
    w.set_met(ROME, CHINA);
    let id = faith(&mut w, ROME);
    let city = capital(w.state(), CHINA);
    w.set_turn(w.state().turn() + 10);
    diplomacy::opinion::start(&mut w, CHINA);
    let score = |w: &WorldMut<'_>, kind| w.state().diplomacy().opinion(CHINA, ROME, kind).value;
    assert_eq!(score(&w, ReligionMissing), -7);
    w.found_city_religion(city, id);
    diplomacy::opinion::city_religion(&mut w, CHINA, None, Some(id));
    assert_eq!(score(&w, ReligionMissing), 0);
    assert_eq!(score(&w, ReligionReceived), 12);
    w.set_leader(CHINA, Some(Leader::Philip));
    faith(&mut w, CHINA);
    diplomacy::opinion::start(&mut w, ROME);
    assert_eq!(
        w.state().diplomacy().opinion(ROME, CHINA, Ayyubid).value,
        -4
    );
}
