//! Imported world samples and local payments use different clocks.
use c6_core::{GovernmentKind, ResourceKind};
#[path = "climate/fertility.rs"]
mod fertility;
#[path = "climate/sites.rs"]
mod sites;
#[path = "climate/storms.rs"]
mod storms;
use super::*;
use crate::WorldMut;
use crate::state::{
    climate::{Consumption, Deforestation, Fuel, MapSize},
    disasters::Occurrence,
};
use c6_core::{RouteTier, Yields};
use c6_rules::disasters::{Severity, Source};

const A: PlayerId = PlayerId::new(0);

pub(super) fn sample(d: &Value, w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let saved = &d["climate"];
    let initial = d["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| {
            matches!(
                p["f"].as_str(),
                Some("FEATURE_JUNGLE" | "FEATURE_MARSH" | "FEATURE_FOREST")
            )
        })
        .count() as i32;
    assert_eq!(initial, saved["initial"]);
    // The category establishes an interval. Its lower bound suffices
    // for this sample, without assuming the number of prior chops.
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    {
        let c = w.climate_mut(); // Replace the earlier power-control dispatch with the imported
        // pre-activation ledger, otherwise its fuel would be paid twice.
        c.accounts.clear();
        c.map_size = Some(MapSize::Standard);
        c.initial_removable = Some(initial);
        c.first_consumption = Some(num(&saved["first"]));
        c.removed_features = initial * 40 / 100;
        c.deforestation_points = num(&saved["points"]) as i32 - 5;
        for row in saved["fuels"].as_array().unwrap() {
            let actor = PlayerId::new(num(&row[0]));
            let account = c.account_mut(actor);
            account.current = num(&saved["previous"][actor.index()]) as i32;
            let resource = if row[1] == "coal" {
                ResourceKind::Coal
            } else {
                ResourceKind::Oil
            };
            let prior = |n: usize| (num(&row[n]) - num(&row[n + 1])) as i32;
            account.fuels.push(Fuel {
                resource,
                total: Consumption {
                    weighted_q8: prior(2),
                    raw_q8: prior(4),
                },
                turn: Consumption::default(),
            });
        }
    };
    w.resume_xp2_climate();
    crate::climate::warming(w);
    let c = w.state().climate();
    for seat in 0..8 {
        let a = c.account(PlayerId::new(seat)).unwrap();
        assert_eq!(a.current, saved["current"][seat as usize]);
        assert_eq!(a.previous, saved["previous"][seat as usize]);
    }
    assert_eq!(c.average_change, saved["average"]);
    assert_eq!(c.worst_change, saved["worst"]);
    assert_eq!(c.favor_change(A), -4);
    assert_eq!(c.deforestation, Some(Deforestation::Extreme));
    assert_eq!(c.modifier_percent, saved["modifier"]);
    assert_eq!(c.next_ice_loss_turns.unwrap(), saved["ice"]);
    assert_eq!(c.next_sea_rise_turns.unwrap(), saved["sea"]);
    assert_eq!(c.total_co2(r, w.state().game_speed()), 1476);
    for i in 0..2 {
        assert_eq!(
            d["turns"][202 - i]["stats"]["CO2"],
            saved[["current", "previous"][i]][0]
        );
    }
}

pub(super) fn rail(d: &Value, w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let stock = |s: &GameState, k| s.players().get(A).unwrap().strategic_amount(k);
    let footprint = |s: &GameState| {
        s.climate()
            .account(A)
            .unwrap()
            .co2(r, s.game_speed(), false)
    };
    assert_eq!(footprint(w.state()), 348);
    let coal = stock(w.state(), ResourceKind::Coal);
    // The surviving engineers with no moves are candidate sites. Restore
    // the same three rail payments without inferring a construction order.
    w.player_mut(A).unwrap().strategic_stock[ResourceKind::Iron.index()] = 3;
    for row in d["treasury"]["engineers"].as_array().unwrap() {
        let plot = PlotId::new(num(&row[0]));
        let (id, _) = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == c6_core::UnitKind::MilitaryEngineer && u.plot == plot)
            .unwrap();
        assert_eq!(w.state().board().route_tier(plot), RouteTier::Railroad);
        assert!(economy::routes::prepare(r, w.state(), A, id).is_none());
        if row[1] != 0 {
            continue;
        }
        w.set_route(plot, RouteTier::None);
        let route = economy::routes::prepare(r, w.state(), A, id).unwrap();
        route.apply(w, A);
        let unit = w.state().units().get(id).unwrap();
        assert!(unit.movement.is_zero());
        assert_eq!(unit.charges, row[2]);
        assert_eq!(w.state().board().route_tier(plot), RouteTier::Railroad);
    }
    assert_eq!(stock(w.state(), ResourceKind::Coal), coal - 3);
    assert_eq!(stock(w.state(), ResourceKind::Iron), 0);
    let c = w.state().climate();
    assert_eq!(
        c.power_emissions,
        2 * r.resource(ResourceKind::Coal).co2_per_resource
    );
    assert_eq!(
        c.unit_emissions,
        r.resource(ResourceKind::Oil).co2_per_resource / 2
    );
    assert_eq!(c.route_emissions, d["climate"]["usage"][2]);
    let a = c.account(A).unwrap();
    for row in d["climate"]["fuels"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r[0] == 0)
    {
        let k = if row[1] == "coal" {
            ResourceKind::Coal
        } else {
            ResourceKind::Oil
        };
        let f = a.fuels.iter().find(|f| f.resource == k).unwrap();
        assert_eq!(f.total.weighted_q8, row[2]);
        assert_eq!(f.turn.weighted_q8, row[3]);
        assert_eq!(f.total.raw_q8, row[4]);
        assert_eq!(f.turn.raw_q8, row[5]);
    }
    assert_eq!(footprint(w.state()), 358);
    assert_eq!(a.current, 339);
    assert_eq!(a.co2(r, w.state().game_speed(), true), 16);
}

#[test]
#[ignore = "requires the prepared 228 pair with climate records"]
fn gotm_228_jungle_fire() {
    let (d, mut s) = restored();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let climate = &d["climate"];
    let rows = climate["fires"].as_array().unwrap();
    let source = Source::RainforestFire;
    let plot = |i: usize| PlotId::new(num(&rows[i]["plot"]));
    let q = plot(5);
    let city = w.state().board().city_owner(q).unwrap();
    let report = report(&d, &d["cities"][1]);
    assert_eq!(
        w.state().cities().get(city).unwrap().plot.index(),
        num(&d["cities"][1]["plot"]) as usize
    );
    assert_eq!(d["start"]["plots"][q.index()]["f"], "FEATURE_JUNGLE");
    // The nearest city is a different player's city-state. The
    // submission places Taruga at 2237, three steps from the new fire.
    let r = stock_rules();
    assert_eq!(d["end"]["plots"][2237]["saved_owner"], 13);
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let taruga = crate::lifecycle::apply_found_city(
        &mut w,
        minor,
        UnitId::NONE,
        PlotId::new(2237),
        "LOC_CITY_NAME_TARUGA".into(),
    );
    w.set_feature(q, Feature::Rainforest);
    w.edit_city(city, |c| {
        c.population = num(&report["Population"]["202"]) as u16
    });
    let event = |row: &Value| {
        let mut e = Occurrence::new(
            num(&row["turn"]),
            source,
            Severity::Major,
            PlotId::new(num(&row["plot"])),
        );
        e.spread = row["spread"].as_bool().unwrap();
        e.end_turn = num(&row["end"]);
        e.population_lost = num(&row["pop"]);
        e.tiles_damaged = num(&row["tiles"]);
        e.units_lost = num(&row["units"]);
        e.fertility_added = num(&row["gains"]) as i32;
        e
    };
    {
        let c = w.climate_mut();
        c.disasters.history.extend(rows[..5].iter().map(event));
        let usage = |i: usize| num(&climate["usage"][i]) as i32;
        c.power_emissions = usage(0);
        c.project_emissions = usage(1);
        c.route_emissions = usage(2);
        c.unit_emissions = usage(3);
    };
    // Use the recorded spread, without choosing a seed for the missing roll.
    let mut events = Vec::new();
    crate::disasters::spread_fire(&mut w, source, plot(4));
    events.extend(w.runtime_mut().take_notices());
    let c = w.state().climate();
    assert_eq!(&c.disasters.history[5..], &[event(&rows[5])]);
    assert_eq!(c.disasters.fertility_entry(q), Some(Yields::ZERO));
    let name =
        crate::state::disasters::EventLocation::City(rows[5]["name"].as_str().unwrap().into());
    assert_eq!(c.disasters.historical_location(5), Some(&name));
    assert_eq!(w.state().current_random_event_at(q), Some(&event(&rows[5])));
    assert!(w.state().current_random_event().is_none());
    assert_eq!(w.state().board().city_owner(q), Some(city));
    w.remove_city(taruga);
    assert_ne!(w.state().disaster_location(q), name);
    assert_eq!(
        w.state().climate().disasters.historical_location(5),
        Some(&name)
    );
    assert_eq!(
        w.state().cities().get(city).unwrap().population,
        report["Population"]["203"]
    );
    assert_eq!(w.state().board().feature(q), Feature::BurningRainforest);
    w.resume_xp2_climate();
    let c = w.state().climate();
    assert_eq!(c.disasters.active_fires, [4, 5]);
    assert_eq!(
        [
            c.power_emissions,
            c.project_emissions,
            c.route_emissions,
            c.unit_emissions
        ],
        [0; 4]
    );
    for turn in 204..=212 {
        w.set_turn(turn);
        crate::disasters::resume_fires(&mut w);
        events.extend(w.runtime_mut().take_notices());
        for i in [4, 5] {
            let age = turn - num(&rows[i]["turn"]);
            let feature = match age {
                0 | 1 => Feature::BurningRainforest,
                2..6 => Feature::BurntRainforest,
                _ => Feature::Rainforest,
            };
            assert_eq!(w.state().board().feature(plot(i)), feature);
            assert_eq!(
                w.state().climate().disasters.fertility(plot(i)),
                Yields::whole(i32::from(age >= 2), i32::from(age >= 6), 0, 0, 0, 0)
            );
        }
    }
    assert!(w.state().climate().disasters.active_fires.is_empty());
}

#[test]
fn extreme_drought_assigns_destruction_rolls_in_inner_ring_order() {
    let (mut state, _, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let plots = [40, 49, 39, 31, 30, 41, 48].map(PlotId::new);
    for &q in &plots[1..] {
        w.claim_plot_for_city(city, q);
        w.set_improvement(q, c6_core::ImprovementKind::Farm);
    }
    let mut rng = *w.gameplay_rng();
    let destroyed = plots.map(|_| {
        let hit = rng.below(100) < 30;
        rng.below(100);
        hit
    });
    assert!(destroyed[1..].contains(&true) && destroyed[1..].contains(&false));
    crate::disasters::start_weather_at(&mut w, c6_rules::weather::DROUGHTS[1], plots[0]);
    assert_eq!(*w.gameplay_rng(), rng);
    let b = w.state().board();
    for i in 1..7 {
        assert_eq!(b.improvement(plots[i]).is_none(), destroyed[i]);
        assert_eq!(b.is_improvement_pillaged(plots[i]), !destroyed[i]);
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with drought records"]
fn gotm_228_drought_traversal_and_expiry() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rows = d["climate"]["droughts"].as_array().unwrap();
    let mut events = Vec::new();
    for turn in 2..=num(&rows.last().unwrap()["end"]) {
        w.set_turn(turn);
        crate::disasters::resume_weather(&mut w);
        events.extend(w.runtime_mut().take_notices());
        for row in rows.iter().filter(|row| row["turn"] == turn) {
            // Condition on the recorded start. Intervening clearing and
            // farm builds outside America are missing from the graph.
            let center = PlotId::new(num(&row["plots"][0]));
            let event = c6_rules::weather::DROUGHTS[num(&row["severity"]) as usize];
            crate::disasters::start_weather_at(&mut w, event, center);
            events.extend(w.runtime_mut().take_notices());
            let ds = &w.state().climate().disasters;
            let last = ds.droughts.last().unwrap();
            assert_eq!(ds.history[last.history].end_turn, row["end"]);
            for (i, p) in last.plots.iter().enumerate() {
                assert_eq!(p.index(), num(&row["plots"][i]) as usize);
            }
            if turn <= 23 {
                assert_eq!(ds.history[last.history].tiles_damaged, row["tiles"]);
            }
        }
        let ds = &w.state().climate().disasters;
        for drought in &ds.droughts {
            assert_eq!(drought.active, turn < num(&rows[drought.history]["end"]));
        }
    }
    assert_eq!(events.len(), 12);
}

#[test]
#[ignore = "requires the prepared 228 pair with climate records"]
fn gotm_228_first_jungle_fire_spread() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rows = d["climate"]["fires"].as_array().unwrap();
    let plot = |i: usize| PlotId::new(num(&rows[i]["plot"]));
    // A two-citizen control exercises the minimum loss condition. The
    // ending owner does not establish the population or owner on T180.
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(2194),
        String::new(),
    );
    w.edit_city(city, |c| c.population = 2);
    assert_eq!(w.state().board().city_owner(plot(3)), Some(city));
    w.set_feature(plot(0), Feature::BurningRainforest);
    let mut events = Vec::new();
    for (turn, from) in [(178, 0), (180, 2)] {
        w.set_turn(turn);
        if turn == 180 {
            w.set_feature(plot(0), Feature::BurntRainforest);
            w.set_feature(plot(2), Feature::BurntRainforest);
        }
        crate::disasters::spread_fire(&mut w, Source::RainforestFire, plot(from));
        events.extend(w.runtime_mut().take_notices());
    }
    let ds = &w.state().climate().disasters;
    assert_eq!(ds.history.len(), 3);
    let extra = d["climate"]["extra"].as_array().unwrap();
    let spread_order: Vec<_> = extra
        .iter()
        .map(|row| PlotId::new(num(&row[0])))
        .filter(|&p| ds.fertility_index(p).is_some())
        .collect();
    assert_eq!(spread_order.len(), 3);
    for (i, p) in spread_order.into_iter().enumerate() {
        assert_eq!(ds.fertility_index(p), Some(i));
        assert_eq!(ds.fertility_entry(p), Some(Yields::ZERO));
    }
    for (e, row) in ds.history.iter().zip(&rows[1..4]) {
        assert_eq!(e.plot.index(), num(&row["plot"]) as usize);
        assert_eq!(e.turn, row["turn"]);
        assert_eq!(e.spread, row["spread"]);
        assert_eq!(e.population_lost, row["pop"]);
        assert_eq!(e.fertility_added, row["gains"]);
    }
    assert_eq!(w.state().cities().get(city).unwrap().population, 1);
}

#[test]
#[ignore = "requires the prepared 228 pair with climate records"]
fn gotm_228_historical_drought_locations() {
    use crate::state::disasters::EventLocation;
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // City v51 locations and names, independent of the drought vectors.
    // Only these competing centers are supplied. Use the first observed
    // population for majors and supply both city-states from the outset.
    let mut centers = [
        (0, 3298, "JERUSALEM"),
        (0, 1736, "ANTIOCH"),
        (2, 1247, "STOCKHOLM"),
        (5, 3435, "MEDINA"),
        (16, 1465, "KUMBI_SALEH"),
        (20, 2230, "NEWCASTLE_UPON_TYNE"),
        (92, 3541, "BIRUTA"),
    ]
    .into_iter()
    .peekable();
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    for (index, row) in d["climate"]["droughts"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let turn = num(&row["turn"]);
        w.set_turn(turn);
        while let Some((since, plot, key)) = centers.next_if(|c| c.0 <= turn) {
            crate::lifecycle::apply_found_city(
                &mut w,
                if since == 0 { minor } else { A },
                UnitId::NONE,
                PlotId::new(plot),
                format!("LOC_CITY_NAME_{key}"),
            );
        }
        let event = c6_rules::weather::DROUGHTS[num(&row["severity"]) as usize];
        crate::disasters::start_weather_at(&mut w, event, PlotId::new(num(&row["plot"])));
        assert_eq!(
            w.state().climate().disasters.historical_location(index),
            Some(&EventLocation::City(row["name"].as_str().unwrap().into())),
            "turn {turn}"
        );
        assert!(crate::current_affected_cities(w.state()).is_empty());
    }
    assert_eq!(w.state().climate().disasters.locations.len(), 12);
}

#[path = "climate/rivers.rs"]
mod rivers;
