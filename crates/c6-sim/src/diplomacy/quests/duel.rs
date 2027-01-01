//! Script contact and envoy decisions with two explicit random city-state seats.
use crate::WorldMut;
use crate::state::{GameState, diplomacy::WarCause};
use crate::{SimRuntime, Simulator, combat, diplomacy, economy, lifecycle, progression};
use c6_core::{CityId, PlayerId};
use c6_rules::{CityState, GovernorKind, GreatPersonClass, Leader, stock_rules};

const ROME: PlayerId = PlayerId::new(0);
const CHINA: PlayerId = PlayerId::new(1);
const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn duel() -> GameState {
    let sim = Simulator::new_stock(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            minors: crate::CityStateSelection {
                seats: &[None, None],
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (id, identity) in [
        (ROME, None),
        (CHINA, None),
        (MOHENJO, Some(CityState::MohenjoDaro)),
        (BOLOGNA, Some(CityState::Bologna)),
    ] {
        let player = w.state().players().get(id).unwrap();
        assert_eq!(player.city_state, identity);
        let settler = *player
            .units
            .iter()
            .find(|&&u| w.state().units().get(u).unwrap().kind == c6_core::UnitKind::Settler)
            .unwrap();
        let plot = lifecycle::can_found_city(w.state(), id, settler).unwrap();
        lifecycle::apply_found_city(&mut w, id, settler, plot, String::new());
    }
    state
}

fn capital(w: &WorldMut<'_>, id: PlayerId) -> CityId {
    w.state().players().get(id).unwrap().capital
}

fn send(w: &mut WorldMut<'_>, major: PlayerId, minor: PlayerId, n: u16) {
    w.set_envoys_available(major, n);
    for _ in 0..n {
        diplomacy::can_send_envoy(w.state(), major, minor).unwrap();
        diplomacy::apply_send_envoy(w, major, minor);
    }
    assert_eq!(w.state().players().get(major).unwrap().envoys_available, 0);
}

#[test]
fn contact_rewards_and_unique_benefits_follow_the_live_lead() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (minor, first, second) in [(MOHENJO, ROME, CHINA), (BOLOGNA, CHINA, ROME)] {
        for major in [first, second] {
            let city = capital(&w, major);
            let before = economy::city_yields(w.state(), city);
            progression::boosts::met(&mut w, major, minor);
            assert!(w.state().quest(major, minor).is_some());
            let after = economy::city_yields(w.state(), city);
            // Prince adds 8% to the total before display rounding. Rome's
            // culture rises from 911 to 1,188 ticks (3.55 to 4.64).
            let tokens = i32::from(major == first);
            assert_eq!(w.state().effective_envoys(major, minor), tokens);
            assert_eq!(
                after.culture - before.culture,
                109 * tokens * i32::from(minor == MOHENJO)
            );
            assert_eq!(
                after.science - before.science,
                108 * tokens * i32::from(minor == BOLOGNA)
            );
        }
    }
    for major in [ROME, CHINA] {
        let city = capital(&w, major);
        w.add_city_building(city, c6_core::BuildingKind::Library);
    }
    let housing = |w: &WorldMut<'_>, major| economy::city_housing(w.state(), capital(w, major));
    let scientist = |w: &mut WorldMut<'_>, major| {
        progression::great_people::settle_great_people(w, major);
        w.state().players().get(major).unwrap().gp_earned[GreatPersonClass::Scientist as usize]
    };
    let roman = housing(&w, ROME);
    let chinese = housing(&w, CHINA);
    let base = [ROME, CHINA].map(|id| scientist(&mut w, id));
    send(&mut w, ROME, MOHENJO, 2);
    send(&mut w, CHINA, BOLOGNA, 2);
    assert_eq!(housing(&w, ROME), roman + 2);
    assert_eq!(scientist(&mut w, CHINA), base[1] + 100);
    send(&mut w, CHINA, MOHENJO, 3);
    send(&mut w, ROME, BOLOGNA, 3);
    assert_eq!(housing(&w, ROME), roman);
    assert_eq!([ROME, CHINA].map(|id| scientist(&mut w, id)), base);
    send(&mut w, CHINA, MOHENJO, 1);
    send(&mut w, ROME, BOLOGNA, 1);
    // The Chinese capital already has river water.
    assert!(
        w.state()
            .has_city_state_bonus(CHINA, CityState::MohenjoDaro)
    );
    assert_eq!(housing(&w, CHINA), chinese);
    assert_eq!(scientist(&mut w, ROME), base[0] + 100);
    diplomacy::war::declare_agreed(&mut w, ROME, BOLOGNA, WarCause::Surprise);
    assert_eq!(w.state().suzerain(BOLOGNA), Some(CHINA));
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 0);
    assert_eq!(scientist(&mut w, ROME), base[0]);
    assert_eq!(scientist(&mut w, CHINA), base[1] + 100);
}

#[test]
fn inherited_war_meets_and_surveys_before_canceling_the_new_quest() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    progression::boosts::met(&mut w, ROME, CHINA);
    for (major, minor) in [(ROME, MOHENJO), (CHINA, BOLOGNA)] {
        progression::boosts::met(&mut w, major, minor);
        send(&mut w, major, minor, 2);
    }
    let calls = w.state().rng().gameplay.call_count();
    diplomacy::war::declare_agreed(&mut w, ROME, CHINA, WarCause::Surprise);
    assert!(w.state().rng().gameplay.call_count() >= calls + 2);
    for (major, minor) in [(ROME, BOLOGNA), (CHINA, MOHENJO)] {
        let plot = w.state().cities().get(capital(&w, minor)).unwrap().plot;
        let p = w.state().players().get(major).unwrap();
        assert!(
            w.state()
                .board()
                .geometry()
                .neighborhood(plot, 1)
                .all(|q| p.discovered.contains(q.index()))
        );
        assert!(w.state().is_at_war(major, minor));
        assert_eq!(w.state().quest(major, minor), None);
        assert_eq!(w.state().effective_envoys(major, minor), 0);
    }
    send(&mut w, CHINA, MOHENJO, 3);
    assert!(!w.state().is_at_war(CHINA, MOHENJO));
    assert!(!w.state().is_at_war(BOLOGNA, MOHENJO));
    assert!(w.state().is_at_war(ROME, BOLOGNA));
}

#[test]
fn virtual_envoys_defend_and_defeat_removes_current_but_not_historical_influence() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for minor in [MOHENJO, BOLOGNA] {
        for major in [CHINA, ROME] {
            progression::boosts::met(&mut w, major, minor);
        }
        send(&mut w, ROME, minor, 3);
    }
    let city = capital(&w, BOLOGNA);
    let defense = |w: &WorldMut<'_>| combat::evaluate_city_defense(w.state(), city);
    let before = defense(&w);
    w.appoint_governor(ROME, GovernorKind::Amani);
    w.assign_governor(ROME, GovernorKind::Amani, city);
    for _ in 0..5 {
        w.advance_governors(ROME);
    }
    assert_eq!(w.state().diplomacy().get(ROME, BOLOGNA).envoys_sent, 3);
    assert_eq!(w.state().most_envoys(BOLOGNA), 5);
    assert_eq!(defense(&w), before + 2);
    let mohenjo = capital(&w, MOHENJO);
    lifecycle::ownership::transfer(&mut w, mohenjo, CHINA, 100);
    assert!(!w.state().players().get(MOHENJO).unwrap().alive);
    assert_eq!(w.state().suzerain(MOHENJO), None);
    assert_eq!(w.state().effective_envoys(ROME, MOHENJO), 0);
    assert_eq!(w.state().effective_envoys(CHINA, MOHENJO), 0);
    assert_eq!(w.state().diplomacy().get(ROME, MOHENJO).max_envoys_sent, 3);
    let rome = capital(&w, ROME);
    lifecycle::ownership::transfer(&mut w, rome, CHINA, 100);
    assert!(!w.state().players().get(ROME).unwrap().alive);
    // OnPlayerDestroyed clears real tokens. The surviving host keeps
    // Amani, but only living senders compete for the defense bonus.
    let relation = w.state().diplomacy().get(ROME, BOLOGNA);
    assert_eq!((relation.envoys_sent, relation.max_envoys_sent), (0, 3));
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 2);
    assert_eq!(w.state().effective_envoys(CHINA, BOLOGNA), 1);
    assert_eq!(w.state().most_envoys(BOLOGNA), 1);
    assert_eq!(defense(&w), before - 2);
}

mod cycles;
mod patrons;

#[test]
fn envoy_lead_tracks_ties_and_roster_changes_without_another_token() {
    let mut state = duel();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.add_envoys(CHINA, BOLOGNA, 3);
    assert_eq!(w.state().most_envoys(BOLOGNA), 3);
    assert_eq!(w.state().suzerain(BOLOGNA), None);
    w.set_alive(CHINA, false);
    assert_eq!(w.state().suzerain(BOLOGNA), Some(ROME));
    w.set_alive(BOLOGNA, false);
    assert_eq!(w.state().suzerain(BOLOGNA), None);
    w.set_alive(BOLOGNA, true);
    assert_eq!(w.state().suzerain(BOLOGNA), Some(ROME));
    w.set_alive(CHINA, true);
    assert_eq!(w.state().suzerain(BOLOGNA), None);
}
