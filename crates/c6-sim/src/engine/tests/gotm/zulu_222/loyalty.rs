//! T211 city activation precedes the still-pending capture of the capital.
use super::{
    wetlands::{found, read},
    *,
};
use crate::diplomacy::loyalty::{LoyaltyTrend, identity_pressure_q8, settle};
use c6_rules::{
    GovernorKind::Victor, GovernorPromotion::GarrisonCommander, MilitaryFormation::Army,
};

#[test]
#[ignore = "requires GOTM 222 pair and pressure sources"]
fn gotm_222_forecasts_survive_the_capital_transfer() {
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let saved = &ratings["production"]["science"];
    let sources = &ratings["pressure"];
    let (r, i) = stock_rules();
    let a = PlayerId::new(0);
    let b = PlayerId::new(4);
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_turn(211);
    w.player_mut(a)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    for row in sources["grievances"].as_array().unwrap() {
        let owner = PlayerId::new(num(&row[0]));
        w.set_met(a, owner);
        w.add_grievances(a, owner, num(&row[1]) as i32);
    }
    let cities = sources["cities"].as_array().unwrap();
    // Before the attack, 2602 is still the Ethiopian capital. Use its
    // last foreign sample, not the new city's one-citizen placement.
    let prior = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2602 && c["owner"] == 4)
        .unwrap();
    let target = found(&mut w, 4, 2602);
    w.edit_city(target, |c| {
        c.population = num(&prior["Population"]["211"]) as u16
    });
    let mut ids = vec![];
    for cap in [1, 0] {
        for row in cities
            .iter()
            .filter(|c| c["capital"] == cap && c["plot"] != 2602)
        {
            let owner = num(&row["owner"]);
            let q = num(&row["plot"]);
            let city = found(&mut w, owner, q);
            ids.push((q, city));
            w.edit_city(city, |c| c.population = num(&row["population"]) as u16);
            w.edit_age(PlayerId::new(owner), |p| {
                p.age = match row["extra_q8"].as_i64().unwrap() {
                    128 => Age::Golden,
                    0 => Age::Normal,
                    -128 => Age::Dark,
                    _ => unreachable!(),
                }
            });
        }
    }
    let id = |q: u32| ids.iter().find(|(plot, _)| *plot == q).unwrap().1;
    let victor = &ratings["actions"]["hires"][6];
    assert_eq!(victor["domestic"], 4);
    let post = id(num(&victor["plot"]));
    w.edit_governors(a, |g, assignments| {
        assignments[Victor as usize] = post;
        g.earned[Victor as usize] = 1 | GarrisonCommander.bit();
        g.sites.push((Victor, post, num(&victor["turns"]) as u8));
    });
    let chamber = r
        .buildings
        .iter()
        .find(|d| d.key == "gov_tall")
        .unwrap()
        .kind;
    economy::create_building(r, &mut w, id(2026), chamber);
    // Control the happiness band at Content. Job histories give Food
    // independently, and the final unit roster supplies the Army ranks.
    for (q, pressure, trend) in [
        (1346, -1160 + 1024, LoyaltyTrend::Losing { turns: 8 }),
        (1643, 720 + 1024, LoyaltyTrend::Gaining { turns: 0 }),
        (2532, 500, LoyaltyTrend::Gaining { turns: 40 }),
    ] {
        let city = id(q);
        let row = &saved[q.to_string()];
        let history = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == q && c["owner"] == 0)
            .unwrap();
        if row["monument"] == true {
            economy::create_building(r, &mut w, city, i.monument);
        }
        let unit = ratings["combat"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["plot"] == q)
            .unwrap();
        assert_eq!(unit["rank"], 2);
        let kind = r.units.iter().find(|u| unit["kind"] == u.key).unwrap().kind;
        let guard = crate::world::spawn_unit(r, &mut w, a, kind, PlotId::new(q), None);
        w.edit_unit(guard, |u| u.formation = Army);
        w.edit_city(city, |c| {
            c.original_owner = PlayerId::new(num(&row["original"]));
            c.occupied = row["occupied"] == 1;
            c.set_loyalty_q8(match q {
                1346 => 10352 + 1332,
                2532 => 50 * 256,
                _ => 100 * 256,
            });
        });
        let rt = SimRuntime::rebuild(w.state());
        let mut output =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
        output.food_q8 = i64::from(num(&history["Food"]["211"])) * 256;
        output.amenities = 0;
        assert_eq!(
            identity_pressure_q8(r, w.state(), w.state().cities().get(city).unwrap()),
            pressure,
            "{q}"
        );
        assert!(settle(r, &mut w, &rt, city, output).is_none());
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            c.identity.last_change_q8 as i64,
            row["last_q8"].as_i64().unwrap(),
            "{q}"
        );
        assert_eq!(c.loyalty_q8(), num(&row["loyalty_q8"]) as i32);
        assert_eq!(c.identity.trend, trend);
    }
    crate::lifecycle::ownership::transfer_at_population(r, &mut w, target, a, 50, 8);
    assert_eq!(w.state().players().get(b).unwrap().capital, id(2155));
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    for (city, pressure) in [(target, 2820), (id(1643), 580 + 1024), (id(2532), 5120)] {
        assert_eq!(
            identity_pressure_q8(r, &restored, restored.cities().get(city).unwrap()),
            pressure
        );
    }
    let c = restored.cities().get(id(2532)).unwrap();
    assert_eq!(c.identity.trend, LoyaltyTrend::Gaining { turns: 40 });
    assert_eq!(
        LoyaltyTrend::at_rate(c.loyalty_q8(), c.identity.last_change_q8 + 5120 - 500),
        LoyaltyTrend::Gaining { turns: 3 }
    );
}

#[test]
#[ignore = "requires GOTM 222 pair and submitted garrisons"]
fn gotm_222_center_arrival_precedes_the_ikanda_garrison() {
    use crate::diplomacy::loyalty::loyalty_per_turn_q8;
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let (r, i) = stock_rules();
    let a = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let city = found(&mut w, 0, 2602);
    let center = PlotId::new(2602);
    let fort = PlotId::new(2530);
    let record = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 2602)
        .unwrap();
    assert!(
        record["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["plot"] == 2530 && d["type"] == "DISTRICT_IKANDA" && d["complete"] == true)
    );
    let tank = ratings["combat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["plot"] == 2602)
        .unwrap();
    assert_eq!(tank["kind"], "tank");
    assert_eq!(tank["rank"], 2);
    let kind = r.units.iter().find(|u| tank["kind"] == u.key).unwrap().kind;
    let ikanda = r.districts.iter().find(|d| d.key == "ikanda").unwrap().kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: ikanda,
            plot: fort,
        },
    );
    let guard = crate::world::spawn_unit(r, &mut w, a, kind, center, None);
    w.edit_unit(guard, |u| u.formation = Army);
    // Vary the guard locations while holding the other pressure terms fixed.
    let scout = crate::world::spawn_unit(r, &mut w, a, i.scout, PlotId::new(2601), None);
    let civilian = crate::world::spawn_unit(r, &mut w, a, i.builder, PlotId::new(2604), None);
    let mut sim = crate::Simulator::from_snapshot(s);
    let rate = |sim: &crate::Simulator| loyalty_per_turn_q8(r, sim.state(), sim.runtime(), city);
    let initial = rate(&sim);
    for (unit, q, extra) in [
        (guard, 2530, 0),
        (scout, 2602, -2),
        (civilian, 2602, -2),
        (guard, 2529, -2),
        (guard, 2530, 0),
    ] {
        sim.state
            .world_mut(&mut sim.deltas)
            .move_unit(unit, PlotId::new(q));
        sim.resolve_arrivals();
        sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
        sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
        assert_eq!(rate(&sim), initial + extra * 256, "{unit:?} at {q}");
        let saved = serde_json::to_vec(sim.state()).unwrap();
        sim = crate::Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
        assert_eq!(rate(&sim), initial + extra * 256);
    }
}
