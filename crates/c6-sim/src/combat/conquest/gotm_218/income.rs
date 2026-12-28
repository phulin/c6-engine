//! Separate the payment, local tourism ledger and next displayed rate.
use super::*;
use crate::{
    engine,
    progression::{self, culture, great_people as gp},
};
use c6_rules::{CityState, Era, GreatPersonClass::Prophet};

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

#[test]
fn gotm_218_payment_keeps_old_earnings_but_forecast_refreshes_next_faith_rate() {
    let (r, i) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = PlayerId::new(0);
    w.set_active_player(actor);
    w.set_turn(147);
    for (center, plot) in SITES {
        let id = lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        let mut d = *w
            .state()
            .districts()
            .get(w.state().cities().get(id).unwrap().districts[0])
            .unwrap();
        d.kind = i.holy_site;
        d.plot = PlotId::new(plot);
        w.claim_plot_for_city(id, d.plot);
        w.insert_district(d);
        w.add_city_building(id, i.shrine);
        if matches!(center, 1859 | 1442 | 1105) {
            w.add_city_building(id, i.temple);
        }
    }
    // Model the nine saved flat points with Bologna. The previous earnings
    // and fractional carry below are independent timing controls.
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        84 * 54,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(minor)
        .unwrap()
        .set_city_state(Some(CityState::Bologna));
    w.set_met(actor, minor);
    w.add_envoys(actor, minor, 3);
    gp::initialize(r, &mut w);
    w.edit_great_people(|g| g.current[Prophet as usize] = None);
    let mut p = w.player_mut(actor).unwrap();
    p.gp_earned_mut()[Prophet as usize] = 4000;
    let mut fractions = p.gp_fractions;
    fractions.earned[Prophet as usize] = 25;
    p.set_gp_fractions(fractions);
    let old = w.state().players().get(actor).unwrap();
    let balance = old.faith_precise();
    let predict = |s: &GameState| {
        economy::power::forecast(r, i, s, &SimRuntime::rebuild(s), actor, None).unwrap()
    };
    let prior = predict(w.state());
    assert_eq!(
        prior.opening.faith_precise - balance,
        prior.opening_income_q8.faith * 25
    );
    assert_eq!(
        gp::unused_faith_q8(r, w.state(), w.state().players().get(actor).unwrap()),
        40 * 256 + 1
    );
    gp::settle_great_people(r, i, &mut w, actor);
    assert_eq!(
        gp::unused_faith_q8(r, w.state(), w.state().players().get(actor).unwrap()),
        30 * 256
    );
    let current = predict(w.state());
    assert_eq!(
        prior.opening_income_q8.faith - current.opening_income_q8.faith,
        10 * 256 + 1
    );
    assert_eq!(
        prior.closing_income_q8.faith,
        current.closing_income_q8.faith
    );
    assert_eq!(prior.net_yields.faith, current.net_yields.faith);
}

// Use an isolated branch of the controlled Caravel capture. Research
// progress only ensures the turn completes the recorded technology.
pub(super) fn pyramids(s: &GameState) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let plot = PlotId::new(3048);
    let city = s.wonder_city(i.pyramids).unwrap();
    let mut state = s.clone();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(147);
    let mut p = w.player_mut(actor).unwrap();
    p.set_era(Era::Modern);
    p.set_current_tech(Some(i.computers));
    p.set_science_overflow(199200);
    let rate = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    assert_eq!(rate(w.state()), 7);
    let mut live = w.state().clone();
    let preview = engine::opening_income(
        r,
        i,
        &mut w,
        actor,
        &mut vec![],
        &mut vec![],
        engine::IncomeScope::OwnerForecast,
    );
    assert_eq!(preview.tourism.locations, [(plot, 8)]);
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .is_empty()
    );
    let mut live_log = DeltaLog::new();
    let mut w = live.world_mut(&mut live_log);
    engine::opening_income(
        r,
        i,
        &mut w,
        actor,
        &mut vec![],
        &mut vec![],
        engine::IncomeScope::Live,
    );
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
    progression::activate_era(r, &mut w, actor);
    assert_eq!((rate(w.state()), ledger(w.state())), (10, 8));
}

// Submission 771432 has one on-map Spy at the foreign capital 2543.
// Vary the return date independently of that observation.
#[test]
fn gotm_218_returning_spy_changes_the_closing_bill_only() {
    use c6_state::espionage::{Assignment, Mission, Spy, Station};
    let (r, ids) = stock_rules();
    let mut state = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(0);
    let other = PlayerId::new(1);
    w.set_turn(147);
    w.set_active_player(owner);
    w.set_met(owner, other);
    let [home, post] = [(owner, 3733), (other, 2543)].map(|(who, plot)| {
        lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            who,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    });
    let plot = w.state().cities().get(post).unwrap().plot;
    let journey = |city, owner, completes| {
        Some(Spy {
            station: Some(Station {
                city,
                owner,
                assignment: Some(Assignment {
                    mission: Mission::Travel,
                    completes,
                    siphon: 0,
                }),
            }),
            ..Default::default()
        })
    };
    let predict =
        |s: &GameState| economy::power::forecast(r, ids, s, &SimRuntime::rebuild(s), owner, None);
    w.edit_spies(owner, |agents| agents.push(journey(post, other, 147)));
    assert!(predict(w.state()).is_none());
    w.update_player_sight(owner, |p, _, _| {
        p.discovered.insert(plot.index());
        p.visible.insert(plot.index());
    });
    let arrival = predict(w.state()).unwrap();
    assert_eq!(arrival.opening.tax.units, 0);
    assert_eq!(arrival.gold_budget.units, 400);
    assert_eq!(
        w.state().players().get(owner).unwrap().off_map_spies(),
        &[0]
    );
    w.edit_spies(owner, |agents| agents[0] = journey(post, other, 148));
    let later = predict(w.state()).unwrap();
    assert_eq!(later.opening, arrival.opening);
    assert_eq!(later.gold_budget.units, 0);
    assert_eq!(later.net_yields.gold - arrival.net_yields.gold, 400);
    // A visible change of owner diverts a traveler immediately, even
    // before the scheduled return. A prisoner remains off the bill.
    w.edit_spies(owner, |agents| {
        agents[0] = journey(post, owner, 148);
        agents.push(Some(Spy {
            captured_by: Some(other),
            ..Default::default()
        }));
    });
    let diverted = predict(w.state()).unwrap();
    assert_eq!(diverted.gold_budget.units, 400);
    crate::espionage::return_spies(r, &mut w, owner, &mut vec![]);
    assert_eq!(
        w.state().players().get(owner).unwrap().espionage.spies[0]
            .unwrap()
            .station
            .unwrap()
            .city,
        home
    );
    assert_eq!(predict(w.state()).unwrap().opening.tax.units, 400);
}
