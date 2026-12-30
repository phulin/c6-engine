//! GOTM 218. Isolate the two Trade owners and the peace requirement.
//! The city handoffs exercise defeat and revival without replaying battles.
use super::*;
use crate::{CaptureDisposition, lifecycle::ownership};
use c6_core::BuildingKind;
use c6_rules::{CityState, Era};

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);
const SAMARKAND: PlayerId = PlayerId::new(2);
const ZANZIBAR: PlayerId = PlayerId::new(3);

fn restored(turn: u32) -> GameState {
    let r = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for kind in [
        PlayerKind::CityState,
        PlayerKind::CityState,
        PlayerKind::FreeCities,
    ] {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            84 * 54,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    w.player_mut(SAMARKAND)
        .unwrap()
        .set_city_state(Some(CityState::Samarkand));
    w.player_mut(ZANZIBAR)
        .unwrap()
        .set_city_state(Some(CityState::Zanzibar));
    w.set_active_player(A);
    let found = |w: &mut crate::WorldMut<'_>, p, plot| {
        lifecycle::apply_found_city(w, p, UnitId::NONE, PlotId::new(plot), String::new())
    };
    let home = found(&mut w, A, 3733);
    w.add_city_building(home, BuildingKind::Lighthouse);
    w.add_city_building(home, BuildingKind::Shipyard);
    found(&mut w, B, 1882);
    found(&mut w, SAMARKAND, 765);
    let city = found(&mut w, ZANZIBAR, 1978);
    w.set_turn(71);
    w.set_met(A, ZANZIBAR);
    w.set_met(B, ZANZIBAR);
    w.set_turn(78);
    w.set_met(A, SAMARKAND);
    w.set_turn(111);
    // The capture establishes hostility, not the original declaration date.
    w.set_war(A, ZANZIBAR, true);
    ownership::transfer(&mut w, city, A, 50);
    assert!(!w.state().players().get(ZANZIBAR).unwrap().alive);
    assert!(!w.state().is_at_war(A, ZANZIBAR));
    ownership::transfer(&mut w, city, B, 100);
    w.set_turn(113);
    ownership::transfer(&mut w, city, PlayerId::new(4), 100);
    w.set_turn(turn);
    ownership::transfer(&mut w, city, A, 50);
    // Use a three-envoy era and bring both totals to the submitted values.
    // Token sources and exact dates after liberation are not inferred.
    w.set_world_era(Era::Medieval);
    ownership::resolve(&mut w, city, CaptureDisposition::Liberate);
    assert_eq!(w.state().suzerain(ZANZIBAR), Some(A));
    w.set_turn(147);
    w.add_envoys(A, ZANZIBAR, 1);
    w.add_envoys(A, SAMARKAND, 5);
    w.add_envoys(B, ZANZIBAR, 1);
    serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap()
}

fn benefits(s: &GameState) -> (i32, [i32; 2]) {
    let r = stock_rules();
    let p = s.players().get(A).unwrap();
    let gold = economy::envoys::Schedule::new(r, s, A)
        .yields(r, s.cities().get(p.capital).unwrap(), None)
        .0
        .gold;
    let imports = ["cinnamon", "cloves"].map(|name| {
        let kind = r.resources.iter().find(|d| d.key == name).unwrap().kind;
        economy::luxuries::supply(r, s, p, kind).unwrap().imported
    });
    (gold, imports)
}

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with Trade recipients"]
fn gotm_218_opening_trade_recipients_after_zanzibar_liberation() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pair["zanzibar_transfers"],
        serde_json::json!([[111, 11, 655369], [114, 62, 786442], [114, 11, 131072]])
    );
    let s = restored(114);
    assert_eq!(s.effective_envoys(A, SAMARKAND), 5);
    assert_eq!(s.effective_envoys(A, ZANZIBAR), 4);
    assert_eq!(s.suzerain(ZANZIBAR), Some(A));
    assert!(s.diplomacy().city_state_peace(B, ZANZIBAR));
    let has = |key: &str| {
        i32::from(
            pair["trade_recipients"][key]
                .as_array()
                .unwrap()
                .contains(&Value::from(0)),
        )
    };
    let gold = 400 * (has("samarkand_small") + has("zanzibar_small"))
        + 400 * (has("samarkand_medium") + has("zanzibar_medium"));
    assert_eq!(benefits(&s), (gold, [has("cinnamon"), has("cloves")]));
}

#[test]
fn liberation_peace_checks_the_reset_clock_once_and_a_later_declaration_refreshes_both_grants() {
    assert_eq!(benefits(&restored(121)), (1600, [1, 1]));
    let mut s = restored(120);
    assert_eq!(benefits(&s), (800, [0, 0]));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, ZANZIBAR);
    w.add_envoys(A, ZANZIBAR, 1);
    assert_eq!(benefits(w.state()), (800, [0, 0]));
    w.set_war(ZANZIBAR, A, true);
    assert_eq!(benefits(w.state()), (800, [0, 0]));
    w.set_turn(157);
    w.set_war(ZANZIBAR, A, false);
    assert_eq!(benefits(w.state()), (1600, [1, 1]));
}

#[test]
fn messenger_outlives_sender_defeat_but_only_living_envoys_compete() {
    use c6_rules::GovernorKind::Amani;
    let mut s = restored(114);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let host = w.state().players().get(ZANZIBAR).unwrap().capital;
    let home = w.state().players().get(B).unwrap().capital;
    // Isolate the visitor by removing the competing delegation.
    w.remove_envoys(A, ZANZIBAR, 4);
    w.player_mut(B).unwrap().set_governor_titles(1);
    w.assign_governor(B, Amani, host);
    for _ in 0..5 {
        w.advance_governors(B);
    }
    assert_eq!(w.state().most_envoys(ZANZIBAR), 3);
    ownership::transfer(&mut w, home, A, 50);
    assert_eq!(w.state().most_envoys(ZANZIBAR), 0);
    assert_eq!(w.state().effective_envoys(B, ZANZIBAR), 2);
    ownership::resolve(&mut w, home, CaptureDisposition::Liberate);
    assert_eq!(w.state().most_envoys(ZANZIBAR), 2);
    assert_eq!(w.state().suzerain(ZANZIBAR), None);
    ownership::transfer(&mut w, host, A, 50);
    assert!(w.state().players().get(B).unwrap().ambassador().is_none());
}
