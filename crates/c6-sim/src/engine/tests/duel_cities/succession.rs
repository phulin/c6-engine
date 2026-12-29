//! Signal order on the default Duel, including saves at city decisions.
use super::*;
use crate::diplomacy::loyalty::Rebellion;
use crate::lifecycle::ownership;
use crate::{
    CityOrder, CombatOrder, Command, GameEvent,
    progression::{culture, religion},
};
use c6_core::ReligionId;
use c6_state::{Delta, PendingCapture, VictoryKind};

const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn checkpoint(s: &GameState) -> Simulator {
    let state = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn faith(w: &mut WorldMut<'_>, founder: PlayerId) -> ReligionId {
    let ids = stock_rules().1;
    w.insert_religion(c6_state::Religion {
        id: ReligionId::NONE,
        founder,
        holy_city: capital(w.state(), founder),
        founder_belief: ids.belief_tithe,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    })
}

fn visitors(w: &mut WorldMut<'_>, host: PlayerId, source: PlayerId) {
    w.set_met(host, source);
    let mut p = w.player_mut(host).unwrap();
    p.tourism_mut().from.resize(2, Default::default());
    p.tourism_mut().from[source.index()].visitors = 2;
}

#[test]
fn capture_checks_capitals_before_conversion_and_leaves_tourism_for_activation() {
    let (r, ids) = stock_rules();
    for (take_capital, population, expected) in [
        (true, 4, Some((ROME, VictoryKind::Domination))),
        (false, 4, Some((CHINA, VictoryKind::Religion))),
        (false, 1, None),
    ] {
        let mut s = duel();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let rome = capital(w.state(), ROME);
        let beijing = capital(w.state(), CHINA);
        let second = capital(w.state(), BOLOGNA);
        ownership::transfer(r, &mut w, second, CHINA, 100);
        let extra = capital(w.state(), MOHENJO);
        ownership::transfer(r, &mut w, extra, ROME, 100);
        let city = if take_capital { beijing } else { second };
        let religion = faith(&mut w, CHINA);
        w.edit_city(rome, |c| c.found_religion(religion));
        w.edit_city(city, |c| {
            c.hp = 1;
            c.population = population;
            c.found_religion(religion);
        });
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
        let attacker = spawn_unit(r, &mut w, ROME, ids.warrior, from, None);
        let mut rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(r, &mut w, &mut rt);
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
        let report = resumed.execute(ROME, keep.clone()).unwrap();
        assert_eq!(sim.execute(ROME, keep).unwrap(), report);
        assert_eq!(sim.state(), resumed.state());
        assert_eq!(
            resumed.state().victory().map(|v| (v.winner, v.kind)),
            expected
        );
        if expected.is_none() {
            assert_eq!(
                lifecycle::activation_victory(r, resumed.state(), CHINA)
                    .unwrap()
                    .kind,
                VictoryKind::Culture
            );
        }
    }
}

#[test]
fn final_capital_rebellion_destroys_the_old_seat_before_free_cities_take_possession() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(CHINA);
    visitors(&mut w, CHINA, ROME);
    w.set_war(ROME, CHINA, true);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    assert_eq!(w.state().cities().get(city).unwrap().owner, free);
    assert!(!w.state().is_at_war(ROME, CHINA));
    let p = w.state().players().get(CHINA).unwrap();
    assert!(!p.alive && p.units.is_empty());
    let claim = w.state().pending_victory().unwrap();
    assert_eq!((claim.winner, claim.kind), (ROME, VictoryKind::Domination));
    assert!(lifecycle::reconcile_defeats(r, &mut w).is_empty());
    let lost = log
        .entries()
        .iter()
        .position(|d| matches!(d, Delta::PlayerEliminated { player: CHINA }))
        .unwrap();
    let transfer = log
        .entries()
        .iter()
        .position(|d| {
            matches!(
                d,
                Delta::CityOwnerChanged {
                    old_owner: CHINA,
                    ..
                }
            )
        })
        .unwrap();
    assert!(lost < transfer);
    let mut sim = checkpoint(&s);
    let mut events = vec![];
    sim.settle_after_action(&mut events);
    assert_eq!(sim.state().victory(), Some(claim));
    let mut sim = checkpoint(sim.state());
    let report = sim.execute(ROME, Command::OneMoreTurn).unwrap();
    assert_eq!(sim.state().active_player(), MOHENJO);
    assert!(
        report
            .events
            .iter()
            .all(|e| !matches!(e, GameEvent::VictoryAchieved { .. }))
    );
    assert_eq!(sim.state().victory(), Some(claim));
}

#[test]
fn liberation_only_reinstates_the_returning_teams_comparisons_across_repeated_losses() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = faith(&mut w, ROME);
    let b = faith(&mut w, CHINA);
    let rome = capital(w.state(), ROME);
    let beijing = capital(w.state(), CHINA);
    w.edit_city(rome, |c| c.found_religion(b));
    w.edit_city(beijing, |c| c.found_religion(a));
    visitors(&mut w, ROME, CHINA);
    visitors(&mut w, CHINA, ROME);
    for (city, lost, survivor) in [
        (beijing, CHINA, ROME),
        (rome, ROME, CHINA),
        (beijing, CHINA, ROME),
    ] {
        // Stage the city under a third party, then at the liberator's
        // decision, without replaying the preceding military campaign.
        let mut w = s.world_mut(&mut log);
        // Bologna holds the surviving major's original capital throughout
        // the liberation. Neither major has a Domination claim.
        let other = capital(w.state(), survivor);
        let substitute = capital(w.state(), BOLOGNA);
        w.transfer_city(other, BOLOGNA);
        w.transfer_city(substitute, survivor);
        ownership::transfer(r, &mut w, city, MOHENJO, 100);
        assert!(!w.state().players().get(lost).unwrap().alive);
        ownership::transfer(r, &mut w, city, survivor, 100);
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
        let mut w = s.world_mut(&mut log);
        w.transfer_city(other, survivor);
        w.transfer_city(substitute, BOLOGNA);
        assert!(s.players().get(lost).unwrap().alive);
        assert!(
            s.cities()
                .get(city)
                .unwrap()
                .has_building(stock_rules().1.palace)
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
    let (r, _) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let rome = capital(w.state(), ROME);
    let city = capital(w.state(), MOHENJO);
    ownership::transfer(r, &mut w, city, CHINA, 100);
    ownership::transfer(r, &mut w, city, ROME, 50);
    // Rome has lost its own capital, but Bologna's hold on it blocks Qin.
    ownership::transfer(r, &mut w, rome, BOLOGNA, 100);
    w.set_pending_capture(Some(PendingCapture {
        city,
        previous_owner: CHINA,
    }));
    assert!(!w.state().players().get(MOHENJO).unwrap().alive);
    for disposition in [CaptureDisposition::Raze, CaptureDisposition::Liberate] {
        let mut sim = checkpoint(&s);
        let events = sim
            .execute(
                ROME,
                Command::City(CityOrder::ResolveCapture { city, disposition }),
            )
            .unwrap()
            .events;
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::PlayerEliminated { player: ROME }))
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::TurnStarted { player: CHINA, .. }))
                .count(),
            1
        );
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
    let (r, ids) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    w.set_active_player(free);
    w.edit_city(city, |c| {
        let f = c.identity.independent.as_mut().unwrap();
        // Exercise the same arrival regardless of which military slot wins.
        f.recruits[..3].fill(Some(ids.horseman));
    });
    let rt = crate::SimRuntime::rebuild(w.state());
    for _ in 0..5 {
        lifecycle::free_cities::activate(r, &mut w, &rt, free);
    }
    let c = w.state().cities().get(city).unwrap();
    let roster = &c.identity.independent.as_ref().unwrap().roster;
    assert_eq!(roster.len(), 3);
    let units = w.state().units();
    for &guard in &roster[..2] {
        assert!(!units.get(guard).unwrap().movement.is_zero());
    }
    let recruit = units.get(roster[2]).unwrap();
    assert_eq!(recruit.kind, ids.horseman);
    assert!(!recruit.movement_start.is_zero());
    assert!(recruit.movement.is_zero());
    assert!(recruit.has_moved);
}
