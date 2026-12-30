//! Separate the payment, local tourism ledger and next displayed rate.
use super::*;
use crate::{
    engine,
    progression::{self, culture},
};
use c6_rules::Era;

const SITES: [(u32, u32); 9] = [
    (2482, 2399),
    (2057, 1888),
    (2317, 2316),
    (3350, 3349),
    (1859, 1776),
    (1442, 1359),
    (1355, 1270),
    (1105, 1019),
    (3636, 3552),
];

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_earned_points_and_captured_wonder_sources() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    let local = |plot| {
        pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["owner"] == 0 && c["plot"] == plot && c["Population"]["147"].is_number())
            .unwrap()
    };
    for (center, plot) in SITES {
        let city = local(center);
        assert!(
            pair["end"]["sites"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["plot"] == plot
                    && s["city"] == city["id"]
                    && s["type"] == "DISTRICT_HOLY_SITE"
                    && s["complete"] == true)
        );
    }
    assert_eq!(local(2880)["Tourism"]["147"], 7);
    assert_eq!(pair["end"]["plots"][3048]["oc"], local(2880)["id"]);
    assert_eq!(pair["turns"][146]["stats"]["TechsAcquired"], 41);
}

// Use an isolated branch of the controlled Caravel capture. Research
// progress only ensures the turn completes the recorded technology.
pub(super) fn pyramids(s: &GameState) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let plot = PlotId::new(3048);
    let city = s.wonder_city(c6_core::WonderKind::Pyramids).unwrap();
    let mut state = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(147);
    let p = w.player_mut(actor).unwrap();
    p.era = Era::Modern;
    p.set_current_tech(Some(c6_core::TechKind::Computers));
    p.set_science_overflow(199200);
    let rate = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    assert_eq!(rate(w.state()), 7);
    engine::opening_income(&mut w, actor, &mut vec![]);
    let ledger = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == plot)
            .unwrap()
            .lifetime
    };
    assert_eq!((rate(w.state()), ledger(w.state())), (8, 8));
    progression::activate_era(&mut w, actor);
    assert_eq!((rate(w.state()), ledger(w.state())), (10, 8));
}

// Submission 771432 has one on-map Spy at the foreign capital 2543.
// Vary the return date independently of that observation.

// The saved Scientist balance and current offer determine the quote.
// The project and its preceding balance are controlled timing inputs.

#[test]
fn gotm_218_listening_post_restores_movement_without_restarting_its_clock() {
    use crate::espionage::{self, Order};
    use crate::state::espionage::{Mission, Spy, Station};
    let r = stock_rules();
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [owner, host] = [0, 1].map(PlayerId::new);
    w.set_turn(141);
    w.set_active_player(owner);
    w.set_met(owner, host);
    let post =
        lifecycle::apply_found_city(&mut w, host, UnitId::NONE, PlotId::new(2543), String::new());
    w.edit_spies(owner, |agents| {
        agents.push(Some(Spy {
            station: Some(Station {
                city: post,
                owner: host,
                assignment: None,
            }),
            ..Default::default()
        }))
    });
    let agent = |s: &GameState| s.players().get(owner).unwrap().espionage.spies[0].unwrap();
    let listen = Order::Operate {
        spy: 0,
        mission: Mission::ListeningPost,
    };
    espionage::validate(r, w.state(), owner, listen).unwrap();
    espionage::apply(&mut w, owner, listen);
    let job = agent(w.state()).station.unwrap().assignment.unwrap();
    assert_eq!(job.completes, 149);
    // The queue records turn 141 and the submission records dominance.
    // It does not date the change. Skip the intervening activations.
    w.player_mut(owner)
        .unwrap()
        .tourism
        .dominant_over
        .insert(host.index());
    for turn in 147..149 {
        w.set_turn(turn);
        espionage::settle(&mut w, owner);
        let spy = agent(w.state());
        assert!(!spy.moves_spent);
        assert_eq!(spy.station.unwrap().assignment, Some(job));
        assert_eq!(spy.choices.count(), 0);
        assert!(espionage::validate(r, w.state(), owner, listen).is_err());
        espionage::finish_operation(&mut w, owner, 0);
        assert!(agent(w.state()).moves_spent);
    }
    // Project completion and the cost of a fresh order under dominance.
    w.set_turn(149);
    espionage::settle(&mut w, owner);
    let spy = agent(w.state());
    assert!(!spy.moves_spent && spy.station.unwrap().assignment.is_none());
    let history = w.state().players().get(owner).unwrap().espionage.missions();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].turn, history[0].level, history[0].plot),
        (149, 1, PlotId::new(2543))
    );
    espionage::validate(r, w.state(), owner, listen).unwrap();
    espionage::apply(&mut w, owner, listen);
    assert_eq!(
        agent(w.state())
            .station
            .unwrap()
            .assignment
            .unwrap()
            .completes,
        153
    );
}
