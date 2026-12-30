//! GOTM 218. The T135 transfers are visible in the summary. Activation
//! order comes from XP2's player processor, not the population samples.
use super::*;
use crate::{
    CaptureDisposition,
    lifecycle::{self, ownership},
};

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_revival_window() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let losses = pair["ownership"]["TOTALCITIESLOST"].as_array().unwrap();
    for (seat, count) in [(62, 1), (3, -1)] {
        assert!(
            losses
                .iter()
                .any(|v| v["turn"] == 135 && v["seat"] == seat && v["count"] == count)
        );
    }
    for city in pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["owner"] == 3)
    {
        for turn in 128..=135 {
            assert!(city["Population"][turn.to_string()].is_null());
        }
    }
    for (plot, population) in [(1882, 2), (2332, 1)] {
        assert!(
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == 3
                    && c["plot"] == plot
                    && c["Population"]["136"] == population)
        );
    }
    let favor = |turn: usize| num(&pair["turns"][turn - 1]["stats"]["Favor"]);
    let award = liberation(0, 3, false);
    assert_eq!(favor(135), 0);
    // Net change after the award. The graph cannot separate upkeep and trades.
    assert_eq!(favor(135) + award, favor(136) + 28);
    assert_eq!([favor(137), favor(138), favor(139)], [243, 214, 185]);
}

#[test]
fn gotm_218_liberation_only_defers_revived_seats_until_next_round() {
    assert_eq!(liberation(0, 3, false), 300);
    assert_eq!(liberation(3, 0, false), 300);
    assert_eq!(liberation(0, 3, true), 100);
}

fn liberation(actor: u32, recipient: u32, alive: bool) -> u32 {
    let r = stock_rules();
    let board = Board::new(84, 54, true, Terrain::Grassland);
    let mut state = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for _ in 0..5 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            84 * 54,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    let a = PlayerId::new(actor);
    let b = PlayerId::new(recipient);
    w.player_mut(a).unwrap().set_leader(Some(Leader::Gitarja));
    w.set_active_player(a);
    let found = |w: &mut crate::WorldMut<'_>, p, x| {
        lifecycle::apply_found_city(w, p, UnitId::NONE, PlotId::new(x), String::new())
    };
    // Additional seats control the position in the roster. The reversed
    // seating and the still-living founder are independent controls.
    for (p, x) in [
        (a, 3733),
        (PlayerId::new(1), 2482),
        (PlayerId::new(2), 2543),
        (PlayerId::new(4), 3304),
    ] {
        found(&mut w, p, x);
    }
    let original = found(&mut w, b, 1969);
    let city = found(&mut w, b, 1882);
    w.edit_city(city, |c| c.population = 2);
    if !alive {
        ownership::transfer(&mut w, original, a, 50);
    }
    ownership::transfer(&mut w, city, a, 50);
    if !alive {
        w.mark_defeated(b);
    }
    w.set_turn(135);
    w.set_met(a, b);
    ownership::resolve(&mut w, city, CaptureDisposition::Liberate);
    let gift = found(&mut w, a, 2332);
    ownership::transfer(&mut w, gift, b, 100);
    let bytes = serde_json::to_vec(&state).unwrap();
    let mut sim = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap())
        .with_runtime_verification(true);
    assert!(sim.state().players().get(b).unwrap().alive);
    assert_eq!(sim.state().revived_this_turn(b), !alive);
    let favor = sim.state().players().get(a).unwrap().diplomatic_favor;
    let mut events = Vec::new();
    for (turn, seat) in (actor + 1..5)
        .filter(|&p| alive || p != recipient)
        .map(|p| (135, p))
        .chain((0..5).map(|p| (136, p)))
    {
        events.clear();
        sim.advance_roster(sim.state().active_player());
        events.extend(sim.runtime_mut().take_events());
        let starts: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                GameEvent::TurnStarted { turn, player } => Some((*turn, *player)),
                _ => None,
            })
            .collect();
        assert_eq!(starts, [(turn, PlayerId::new(seat))]);
        assert_eq!(sim.state().revived_this_turn(b), !alive && turn == 135);
    }
    favor.try_into().unwrap()
}
