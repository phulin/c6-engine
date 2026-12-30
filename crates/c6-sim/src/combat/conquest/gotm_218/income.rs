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
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    w.set_active_player(actor);
    w.set_turn(147);
    for (center, plot) in SITES {
        let id = lifecycle::apply_found_city(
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
    gp::initialize(&mut w);
    w.edit_great_people(|g| g.current[Prophet as usize] = None);
    // Back out exactly one regular deposit from the saved balance.
    // This controls the prior stock, irrespective of earlier projects.
    w.change_person_points_precise(actor, Prophet, (185_686 - 30 * 256) * 25);
    let mut p = w.player_mut(actor).unwrap();
    p.gp_earned_mut()[Prophet as usize] = 4000;
    let mut fractions = p.gp_fractions;
    fractions.earned[Prophet as usize] = 25;
    p.set_gp_fractions(fractions);
    let old = w.state().players().get(actor).unwrap();
    let balance = old.faith_precise();
    let predict = |s: &GameState| {
        economy::power::forecast(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            i,
            actor,
            None,
        )
        .unwrap()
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
    assert_eq!(prior.opening.unused_faith_q8, 40 * 256 + 1);
    assert_eq!(prior.closing_unused_faith_q8, 30 * 256);
    let prophet = prior.great_people[Prophet as usize];
    assert_eq!(prophet.balance_precise, 185_686 * 25);
    assert_eq!(prophet.earned_precise, 30 * 6400);
    assert_eq!(prophet.patronage, None);
    gp::settle_great_people(i, &mut w, actor);
    let live = w.state().players().get(actor).unwrap();
    assert_eq!(
        i64::from(live.gp_points[Prophet as usize]) * 64
            + i64::from(live.gp_fractions.balance[Prophet as usize]),
        prophet.balance_precise
    );
    assert_eq!(
        gp::unused_faith_q8(r, w.state(), w.state().players().get(actor).unwrap()),
        30 * 256
    );
    let current = predict(w.state());
    assert_eq!(
        current.opening.unused_faith_q8,
        prior.closing_unused_faith_q8
    );
    assert_eq!(
        current.great_people[Prophet as usize].balance_precise,
        prophet.balance_precise + 30 * 6400
    );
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
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(147);
    let mut p = w.player_mut(actor).unwrap();
    p.set_era(Era::Modern);
    p.set_current_tech(Some(i.computers));
    p.set_science_overflow(199200);
    let rate = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    assert_eq!(rate(w.state()), 7);
    let mut live = w.state().clone();
    let preview = engine::opening_income(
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
    let mut live_log = crate::SimRuntime::setup();
    let mut w = live.world_mut(&mut live_log);
    engine::opening_income(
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
    progression::activate_era(&mut w, actor);
    assert_eq!((rate(w.state()), ledger(w.state())), (10, 8));
}

// Submission 771432 has one on-map Spy at the foreign capital 2543.
// Vary the return date independently of that observation.
#[test]
fn gotm_218_returning_spy_changes_the_closing_bill_only() {
    use crate::state::espionage::{Assignment, Mission, Spy, Station};
    let (r, ids) = stock_rules();
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let other = PlayerId::new(1);
    w.set_turn(147);
    w.set_active_player(owner);
    w.set_met(owner, other);
    let [home, post] = [(owner, 3733), (other, 2543)].map(|(who, plot)| {
        lifecycle::apply_found_city(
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
    let predict = |s: &GameState| {
        economy::power::forecast(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            ids,
            owner,
            None,
        )
    };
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
    crate::espionage::return_spies(&mut w, owner, &mut vec![]);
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

// The saved Scientist balance and current offer determine the quote.
// The project and its preceding balance are controlled timing inputs.
#[test]
fn gotm_218_forecast_prices_current_offers_after_project_credit_without_drawing() {
    use crate::state::{ProductionItem, ProductionOrder, great_people::Offer};
    use c6_rules::GreatPersonClass::Scientist;
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    w.set_turn(147);
    let city = lifecycle::apply_found_city(
        i,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(3464),
        String::new(),
    );
    let plot = PlotId::new(3632);
    w.claim_plot_for_city(city, plot);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot,
        },
    );
    w.add_city_building(city, i.library);
    let person = c6_rules::great_people::individuals()
        .find(|(_, d)| d.key == "dmitri_mendeleev")
        .unwrap()
        .0;
    w.edit_great_people(|g| {
        g.initialized = true;
        g.current[Scientist as usize] = Some(Offer {
            person,
            cost: 545,
            claimant: None,
            passed: Default::default(),
        });
    });
    w.player_mut(actor).unwrap().set_faith_precise(996_093 * 25);
    let item = ProductionItem::Project(
        r.projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(city).unwrap(),
        item,
    );
    economy::queue::place_order(
        &mut w,
        city,
        ProductionOrder {
            item,
            cost,
            progress: cost - 1,
            fraction: 0,
        },
        true,
    );
    let rt = SimRuntime::rebuild(w.state());
    let predict = |s: &GameState| {
        economy::power::forecast(crate::World::from_parts(r, s, &rt), i, actor, None).unwrap()
    };
    // Campus, Library and a zero-progress project grant 2 + 10.
    w.change_person_points_precise(actor, Scientist, (107_280 - 12 * 256) * 25);
    let before = w.state().clone();
    let result = predict(w.state());
    assert_eq!(&before, w.state());
    assert_eq!(result.activation[0].completed, Some(item));
    let account = result.great_people[Scientist as usize];
    assert_eq!(account.balance_precise, 107_280 * 25);
    assert_eq!(account.earned_precise, 12 * 6400);
    let quote = account.patronage.unwrap();
    assert_eq!(quote.person, person);
    assert_eq!((quote.gold, quote.faith), (2090, 1410));
    assert!(quote.affordable_faith && !quote.affordable_gold);
    let mut live = before.clone();
    let mut live_log = crate::SimRuntime::setup();
    let mut write = live.world_mut(&mut live_log);
    gp::settle_great_people(i, &mut write, actor);
    economy::settle_city_activation(&mut write, city);
    let choice = gp::choices(r, &live, actor)
        .find(|c| c.person == person)
        .unwrap();
    assert_eq!(
        (choice.gold_cost, choice.faith_cost),
        (Some(quote.gold), Some(quote.faith))
    );
    // Reaching the threshold via the project would recruit immediately
    // for a non-human seat. Do not inspect a rival or draw the next offer.
    w.change_person_points(actor, Scientist, 12600);
    let funded = predict(w.state());
    let account = funded.great_people[Scientist as usize];
    assert_eq!(account.balance_precise, 107_280 * 25 + 126 * 6400);
    assert_eq!(account.patronage, None);
    assert_eq!(
        w.state().great_people().offer(Scientist).unwrap().person,
        person
    );
}

#[test]
fn gotm_218_listening_post_restores_movement_without_restarting_its_clock() {
    use crate::espionage::{self, Order};
    use crate::state::espionage::{Mission, Spy, Station};
    let (r, ids) = stock_rules();
    let mut state = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [owner, host] = [0, 1].map(PlayerId::new);
    w.set_turn(141);
    w.set_active_player(owner);
    w.set_met(owner, host);
    let post = lifecycle::apply_found_city(
        ids,
        &mut w,
        host,
        UnitId::NONE,
        PlotId::new(2543),
        String::new(),
    );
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
    espionage::apply(ids, &mut w, owner, listen, &mut vec![]);
    let job = agent(w.state()).station.unwrap().assignment.unwrap();
    assert_eq!(job.completes, 149);
    // The queue records turn 141 and the submission records dominance.
    // It does not date the change. Skip the intervening activations.
    w.player_mut(owner)
        .unwrap()
        .tourism_mut()
        .dominant_over
        .insert(host.index());
    for turn in 147..149 {
        w.set_turn(turn);
        espionage::settle(ids, &mut w, owner, &mut vec![]);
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
    espionage::settle(ids, &mut w, owner, &mut vec![]);
    let spy = agent(w.state());
    assert!(!spy.moves_spent && spy.station.unwrap().assignment.is_none());
    let history = w.state().players().get(owner).unwrap().espionage.missions();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].turn, history[0].level, history[0].plot),
        (149, 1, PlotId::new(2543))
    );
    espionage::validate(r, w.state(), owner, listen).unwrap();
    espionage::apply(ids, &mut w, owner, listen, &mut vec![]);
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
