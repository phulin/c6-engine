//! Limits from integer city series and exact empire rates, independent of orders.
use super::*;

fn recorded(pair: &Value, graph: &str, turn: usize) -> i64 {
    let sample = &pair["graphs"][graph][turn - 1];
    assert_eq!(sample[0], turn);
    (sample[1].as_f64().unwrap() * 256.) as i64
}

fn series(pair: &Value, index: usize) -> &Value {
    pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == pair["cities"][index]["uid"])
        .unwrap()
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_science_across_all_recorded_cities() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let cities = pair["cities"].as_array().unwrap();
    let histories: Vec<_> = (0..9).map(|j| series(&pair, j)).collect();
    // Empire ticks beyond the sum of whole city rates, including any
    // non-city income. Do not assign the difference to any specific city.
    for (turn, extra) in (86..=104).zip([
        552, 737, 737, 752, 494, 466, 595, 799, 671, 799, 799, 671, 1049, 933, 959, 1174, 1214,
        1355, 1239,
    ]) {
        let key = turn.to_string();
        let count = cities
            .iter()
            .take_while(|c| num(&c["appeared"]) < turn as u32)
            .count();
        let total = histories[..count]
            .iter()
            .map(|c| c["Science"][&key].as_i64().unwrap())
            .sum::<i64>();
        assert_eq!(
            recorded(&pair, "SCIENCEPERTURN", turn) - total * 256,
            extra,
            "T{turn}"
        );
        if (88..=91).contains(&turn) {
            assert_eq!(count, 6);
            let others: Vec<_> = histories[..count]
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != 1)
                .map(|(_, c)| num(&c["Science"][&key]))
                .collect();
            assert_eq!(others, [6, 7, 2, 1, if turn < 90 { 1 } else { 2 }]);
        }
    }
}

// Pricing experiments only. Use the surviving directed paths independently
// of whether they were the paths selected at launch.
fn dispatch(w: &mut WorldMut<'_>, path: &[u32]) -> Yields {
    let (r, i) = stock_rules();
    let path = path.iter().copied().map(PlotId::new).collect::<Vec<_>>();
    let start = path[0];
    let end = *path.last().unwrap();
    let origin = w.state().city_at_plot(start).unwrap().0;
    let destination = w.state().city_at_plot(end).unwrap().0;
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in &path {
            s.discovered.insert(p.index());
        }
    });
    w.remember_itinerary(origin, destination, path.clone());
    let trader = spawn_unit(r, w, ACTOR, i.trader, start, None);
    let route = trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap();
    assert_eq!(route.path, path);
    let before = trade::city_trade_route_yields(r, w.state(), origin);
    trade::apply_establish_route(r, i, w, route);
    trade::city_trade_route_yields(r, w.state(), origin) - before
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_niani_and_tadmekka_recorded_launches() {
    let (pair, mut state, _) = through_t90();
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(93);
    merchants::activate(&pair, &mut w, "ibn_fadlan", 155);
    w.set_turn(99);
    // Route 38 names Egypt's component, not the later Malian one.
    // Compare both Campus states as the completion date remains unknown.
    let old = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["uid"] == 48)
        .unwrap();
    assert_eq!(old["owner"], 3);
    assert_eq!(old["id"], 327684);
    assert_eq!(old["plot"], 3649);
    assert_eq!(old["Population"]["101"], 5);
    assert!(old["Population"]["102"].is_null());
    let city = &pair["cities"][10];
    assert_eq!(city["plot"], 3649);
    assert_eq!(city["appeared"], 125);
    assert!(city["founded"].is_null());
    let owner = PlayerId::new(3);
    w.set_met(ACTOR, owner);
    crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(3830),
        String::new(),
    );
    let plot = PlotId::new(3649);
    let settler = spawn_unit(r, &mut w, owner, i.settler, plot, None);
    let akhetaten =
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, settler, plot, String::new());
    let home = w.state().players().get(ACTOR).unwrap().capital;
    assert_eq!(
        trade::route_yields(r, w.state(), home, akhetaten).science,
        0
    );
    district(&pair, &mut w, akhetaten, 3647, i.campus, "DISTRICT_CAMPUS");
    let niani = dispatch(
        &mut w,
        &[3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649],
    );
    assert_eq!(niani.science, 100);
    let trader = w
        .state()
        .trade_routes()
        .iter()
        .find(|(_, route)| route.destination == akhetaten)
        .unwrap()
        .1
        .trader_unit;
    for turn in [100, 101] {
        w.set_turn(turn);
        trade::settle_routes(r, &mut w, ACTOR);
    }
    assert_eq!(
        w.state().units().get(trader).unwrap().plot,
        PlotId::new(3229)
    );
    let before = trade::city_trade_route_yields(r, w.state(), home);
    let free = crate::lifecycle::ownership::rebel(
        r,
        &mut w,
        akhetaten,
        crate::diplomacy::loyalty::Rebellion::Free,
    )
    .unwrap();
    assert_eq!(
        before - trade::city_trade_route_yields(r, w.state(), home),
        niani
    );
    let recalled = w.state().units().get(trader).unwrap();
    assert_eq!(recalled.plot, PlotId::new(3059));
    assert!(recalled.movement.is_zero());
    assert!(!trade::is_active_trader(w.state(), trader));
    let capital = series(&pair, 0);
    assert_eq!(capital["Science"]["101"], 8);
    assert_eq!(capital["Science"]["102"], 7);
    akhetaten_capture(&pair, w.state().clone(), akhetaten, free);

    w.set_turn(103);
    let tadmekka = dispatch(
        &mut w,
        &[
            3476, 3477, 3478, 3395, 3396, 3312, 3229, 3230, 3231, 3147, 3064, 2980, 2981, 2982,
            2899, 2900,
        ],
    );
    assert_eq!(tadmekka.faith, 200);
    // A Happy city with the recorded population and integral flat
    // sources has these candidate bases. Test the Q8 deltas separately.
    for (j, turn, field, graph, base, bonus, remainder) in [
        (0, 99, "Science", "SCIENCEPERTURN", 1664, niani.science, 0),
        (3, 103, "Faith", "FAITHPERTURN", 2048, tadmekka.faith, -1),
    ] {
        let rates = &series(&pair, j)[field];
        let rate = |amount| {
            let mut income = economy::IncomeQ8 {
                science: amount,
                faith: amount,
                ..Default::default()
            };
            income.modify(Yields::ZERO, 10);
            if j == 0 { income.science } else { income.faith }
        };
        let before = rate(base);
        let after = rate(base + i64::from(bonus) * 256 / 100);
        assert_eq!(rates[turn.to_string()], before / 256);
        assert_eq!(rates[(turn + 1).to_string()], after / 256);
        assert_eq!(
            recorded(&pair, graph, turn + 1) - recorded(&pair, graph, turn) - (after - before),
            remainder
        );
    }
}

fn project(key: &str) -> ProductionItem {
    ProductionItem::Project(
        stock_rules()
            .0
            .projects
            .iter()
            .find(|p| p.key == key)
            .unwrap()
            .kind,
    )
}

#[test]
fn gotm_226_project_uses_unlocked_suguba_and_rechecks_damage() {
    let (r, _) = stock_rules();
    let (mut state, city) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let plot = PlotId::new(54);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District { kind: hub(), plot },
    );
    let item = project("commercial_hub_investment");
    // The leader alone does not populate the district build map in a partial import.
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    w.player_mut(ACTOR)
        .unwrap()
        .unique_districts_mut()
        .insert(hub().index());
    order(&mut w, city, item);
    let id = w.state().board().district(plot).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    let rt = SimRuntime::rebuild(w.state());
    assert!(economy::credit_production(r, &mut w, &rt, city, 1000).is_none());
    let c = w.state().cities().get(city).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!(c.project_yields_q8, [0; 4]);
    w.edit_district(id, |d| d.pillaged = false);
    w.set_fallout(plot, 2);
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    w.set_fallout(plot, 0);
    assert!(economy::can_produce(r, w.state(), city, item).is_ok());
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_tadmekka_prayers() {
    use crate::progression::great_people as gp;
    use c6_rules::{GreatPersonClass::Prophet, ProjectYield};
    let (pair, mut state, _) = through_t90();
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = w.state().city_at_plot(PlotId::new(3476)).unwrap().0;
    crate::climate::coast::claim(r, &mut w, city, PlotId::new(3308));
    district(&pair, &mut w, city, 3308, i.holy_site, "DISTRICT_HOLY_SITE");
    gp::initialize(r, &mut w);
    // The five recorded Prophet awards fill the Standard map limit at T47.
    w.edit_great_people(|g| g.current[Prophet as usize] = None);
    let history = series(&pair, 3);
    let prayers = project("holy_site_prayers");
    let sample = |t| recorded(&pair, "FAITHPERTURN", t);
    let mut prior = 0;
    // Supply the recorded tech counts, not a reconstruction of tech choices.
    // A single constant production input isolates project conversion and price.
    for (turn, techs) in (92..=108).zip([
        16, 16, 17, 18, 18, 18, 18, 18, 19, 19, 19, 19, 20, 21, 21, 21, 21,
    ]) {
        w.set_turn(turn);
        w.player_mut(ACTOR)
            .unwrap()
            .set_techs(c6_core::BitMask128((1u128 << techs) - 1));
        if turn == 92 {
            order(&mut w, city, prayers);
        }
        gp::settle_great_people(r, i, &mut w, ACTOR);
        let unused = |s: &GameState| gp::unused_faith_q8(r, s, s.players().get(ACTOR).unwrap());
        let before = unused(w.state());
        let mut opening =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
        opening.production_q8 = 1971;
        opening.overflow_cap_q8 = 1971;
        assert_eq!(
            history["Production"][turn.to_string()],
            opening.production_q8 / 256
        );
        let rt = SimRuntime::rebuild(w.state());
        let step = economy::settle_opening(r, &mut w, &rt, city, opening).unwrap();
        assert_eq!(step.completed, (turn == 107).then_some(prayers), "T{turn}");
        let award = unused(w.state()) - before;
        assert_eq!(award, if turn == 107 { 28 * 256 } else { 0 });
        let conversion =
            w.state().cities().get(city).unwrap().project_yields_q8[ProjectYield::Faith as usize];
        assert_eq!(conversion, if turn < 108 { 292 } else { 0 });
        let mut output = economy::IncomeQ8 {
            faith: if turn < 103 { 7 * 256 } else { 9 * 256 },
            ..Default::default()
        };
        output.faith += i64::from(conversion);
        output.modify(Yields::ZERO, 10);
        assert_eq!(history["Faith"][(turn + 1).to_string()], output.faith / 256);
        let current = output.faith + award;
        if turn >= 103 {
            let t = turn as usize;
            assert_eq!(sample(t + 1) - sample(t), current - prior, "T{turn}");
        }
        prior = current;
    }
}
mod history;

// Isolate the two combat outcomes. Neither the missing attack orders nor
// the health and garrison before each hit are reconstructed here.
fn akhetaten_capture(pair: &Value, mut state: GameState, city: CityId, free: PlayerId) {
    use crate::{combat, diplomacy::loyalty::Rebellion, lifecycle::ownership};
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let norway = PlayerId::new(4);
    let other = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        norway,
        UnitId::NONE,
        PlotId::new(1575),
        String::new(),
    );
    w.set_turn(123);
    assert_eq!(
        ownership::rebel(r, &mut w, other, Rebellion::Free),
        Some(free)
    );
    w.set_turn(125);
    let plot = PlotId::new(3649);
    let attacker = spawn_unit(r, &mut w, ACTOR, i.warrior, PlotId::new(3566), None);
    w.edit_city(city, |c| {
        c.hp = 1;
        c.outer_hp = 0;
        c.population = 6;
    });
    let plan = combat::AttackPlan {
        priority: false,
        defense: Default::default(),
        attacker,
        mode: c6_rules::AttackMode::Melee,
        target: combat::CombatTarget::City(city),
        target_plot: plot,
    };
    let rt = crate::SimRuntime::rebuild(w.state());
    let result = combat::apply_unit_attack(r, &mut w, &rt, plan);
    assert_eq!(result.city_captured, Some(city));
    assert_eq!(
        series(pair, 10)["Population"]["126"],
        w.state().cities().get(city).unwrap().population
    );
    // Suppress earlier incidents to expose any spurious raid from the
    // losing city. A surviving Free City still accepts the first incident.
    w.record_aggressor(PlotId::new(1575), ACTOR);
    let raid = w
        .state()
        .cities()
        .get(other)
        .unwrap()
        .identity
        .independent
        .as_ref()
        .unwrap()
        .retaliation
        .as_ref()
        .unwrap();
    assert_eq!(raid.sequence, 1);
}

mod niani;
