use super::*;
use crate::economy::power;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_rules::GovernorPromotion::*;

fn solar() -> c6_core::ImprovementKind {
    stock_rules()
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind
}

pub(super) fn check(pair: &Value, mut s: GameState, owner: PlayerId, cities: [CityId; 6]) {
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(242);
    let [capital, second, third, fifth, sixth, eighth] = cities;
    for (city, n) in [(capital, 3116), (second, 3702), (fifth, 2617)] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot,
            },
        );
    }
    let building = |key: &str| r.buildings.iter().find(|d| d.key == key).unwrap().kind;
    for city in [capital, second, third, fifth] {
        w.add_city_building(city, BuildingKind::Factory);
        w.add_city_building(city, building("broadcast_center"));
    }
    w.add_city_building(second, building("stock_exchange"));
    for city in [second, third] {
        w.add_city_building(city, BuildingKind::CoalPowerPlant);
    }
    w.add_city_building(capital, BuildingKind::OilPowerPlant);
    w.player_mut(owner).unwrap().set_governor_titles(4);
    w.assign_governor(owner, c6_rules::GovernorKind::Reyna, third);
    for title in [ForestryManagement, TaxCollector, RenewableEnergy] {
        w.promote_governor(owner, title);
    }
    for _ in 0..5 {
        w.advance_governors(owner);
    }
    for (city, n) in [
        (capital, 3201),
        (third, 2866),
        (sixth, 2363),
        (sixth, 2359),
        (eighth, 2772),
    ] {
        assert_eq!(pair["end"]["plots"][n]["im"], "IMPROVEMENT_SOLAR_FARM");
        let plot = PlotId::new(n as u32);
        w.transfer_territory(city, plot);
        w.set_improvement(plot, solar());
    }
    // Only the three positive fuel deliveries survive in these cities.
    // Supply the five converted units. This does not reconstruct income.
    w.player_mut(owner).unwrap().strategic_stock_mut()[ResourceKind::Coal.index()] = 5;
    let deliveries = power::dispatch(&mut w, owner, None);
    assert_eq!(
        deliveries
            .iter()
            .map(|d| (d.host, d.city, d.units, d.power))
            .collect::<Vec<_>>(),
        [
            (second, second, 3, 11),
            (third, third, 1, 4),
            (third, capital, 1, 4)
        ]
    );
    let mut events = Vec::new();
    crate::engine::report_progress(&mut w, &mut events);
    let payments = events
        .iter()
        .filter_map(|e| match e {
            crate::GameEvent::ResourceConsumed {
                player,
                resource,
                amount,
            } => Some((*player, *resource, *amount)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(payments, [3, 1, 1].map(|n| (owner, ResourceKind::Coal, n)));
    for (city, site, workers, free, temporary, demand) in [
        (capital, 2947, 0, 2, 4, 8),
        (second, 3365, 3, 0, 11, 11),
        (third, 2867, 0, 4, 4, 8),
        (fifth, 2614, 3, 0, 0, 8),
        (sixth, 2529, 0, 4, 0, 3),
        (eighth, 2353, 1, 2, 0, 3),
    ] {
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            (
                power::free_power(r, w.state(), c),
                c.temporary_power(),
                c.required_power(r)
            ),
            (free, temporary, demand)
        );
        let plot = PlotId::new(site);
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(owner)).science,
            300
        );
        w.edit_city(city, |c| c.worked_plots = vec![plot; workers]);
    }
    // Isolate the outer cities. Supply the missing non-local amenities
    // in aggregate, keeping the observed content tier. The other jobs
    // contribute no Science.
    for (city, grants) in [(fifth, 8), (sixth, 6), (eighth, 7)] {
        w.edit_city(city, |c| c.luxury_amenities = grants);
        let center = w.state().cities().get(city).unwrap().plot.index();
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == center)
            .unwrap();
        assert!((0..=2).contains(&economy::city_net_amenities(r, w.state(), city)));
        assert_eq!(
            economy::city_output_whole(r, w.state(), city)[3],
            num(&row["Science"]["243"]) as i32,
            "{center}"
        );
        if city == fifth {
            // Supply the missing power in isolation. No T242 source log.
            w.edit_city(city, |c| c.power_supplied = c.required_power(r));
            assert_eq!(
                economy::city_output_whole(r, w.state(), city)[3],
                num(&row["Science"]["242"]) as i32
            );
            w.edit_city(city, |c| c.power_supplied = 0);
        }
    }
    inner(pair, w.state().clone(), owner, [capital, second, third]);
    // Supplied swap at the two saved sites. The donor's other Solar
    // Farm alone cannot keep its Lab running.
    let p = PlotId::new(2363);
    w.transfer_territory(fifth, PlotId::new(2447));
    assert!(!w.state().cities().get(fifth).unwrap().ever_generated_power);
    economy::citizens::swap(r, w.state(), owner, fifth, p)
        .unwrap()
        .apply(&mut w);
    assert!(w.state().cities().get(fifth).unwrap().ever_generated_power);
    assert!(!power::fully_powered(
        r,
        w.state(),
        w.state().cities().get(sixth).unwrap()
    ));
}

#[test]
fn annexing_damaged_solar_attaches_power_before_repair_and_releases_it_on_pillage() {
    let r = stock_rules();
    let (mut s, city, _) = policy_cities();
    let owner = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let other = found(&mut w, owner, 59);
    let plot = PlotId::new(57);
    w.transfer_territory(other, plot);
    w.set_improvement(plot, solar());
    w.set_improvement_pillaged(plot, true);
    w.add_city_building(city, BuildingKind::ResearchLab);
    let read = |s: &GameState| {
        let c = s.cities().get(city).unwrap();
        (
            power::free_power(r, s, c),
            power::fully_powered(r, s, c),
            c.ever_generated_power,
        )
    };
    assert_eq!(read(w.state()), (0, false, false));
    economy::citizens::swap(r, w.state(), owner, city, plot)
        .unwrap()
        .apply(&mut w);
    assert!(w.state().board().is_improvement_pillaged(plot));
    assert_eq!(read(w.state()), (2, false, true));
    w.set_improvement_pillaged(plot, false);
    assert_eq!(read(w.state()), (4, true, true));
    w.set_improvement_pillaged(plot, true);
    assert_eq!(read(w.state()), (0, false, true));
    w.set_improvement_pillaged(plot, false);
    assert_eq!(read(w.state()), (2, false, true));
}

// Stage only the foreign districts and routes contributing Science.
// The edge vectors survive, the alliance agreement date does not.
fn inner(pair: &Value, mut s: GameState, owner: PlayerId, [capital, second, third]: [CityId; 3]) {
    use crate::state::diplomacy::{Deal, Terms};
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(243);
    let ally = PlayerId::new(7);
    w.set_met(owner, ally);
    let mut add_district = |city, n, kind| {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(&mut w, city, ProductionItem::District { kind, plot });
    };
    for (city, n) in [(capital, 3199), (second, 3534), (third, 2779)] {
        add_district(city, n, DistrictKind::HolySite);
    }
    for (origin, center, site, started_turn, path) in [
        (
            capital,
            2853,
            2769,
            218,
            vec![
                3115, 3031, 3030, 3029, 2944, 2943, 2942, 2858, 2857, 2856, 2939, 2854, 2853,
            ],
        ),
        (
            second,
            3774,
            3773,
            222,
            vec![
                3450, 3449, 3448, 3532, 3531, 3530, 3529, 3528, 3611, 3610, 3693, 3692, 3691, 3690,
                3774,
            ],
        ),
    ] {
        let destination = found(&mut w, ally, center);
        let plot = PlotId::new(site);
        w.transfer_territory(destination, plot);
        complete(
            &mut w,
            destination,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot,
            },
        );
        let trader_unit =
            crate::world::spawn_unit(&mut w, owner, UnitKind::Trader, PlotId::new(path[0]), None);
        w.add_trade_route(crate::state::TradeRoute {
            owner,
            origin,
            destination,
            trader_unit,
            path: path.into_iter().map(PlotId::new).collect(),
            started_turn,
            turns_remaining: 0,
        });
        assert_eq!(
            economy::trade::city_trade_route_yields(r, w.state(), origin).science,
            100
        );
    }
    w.add_deal(Deal {
        from: owner,
        to: ally,
        active: true,
        expires: 244,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Research),
            ..Default::default()
        },
    });
    let building = |key: &str| r.buildings.iter().find(|d| d.key == key).unwrap().kind;
    for city in [capital, second, third] {
        for key in ["shrine", "temple", "wat"] {
            w.add_city_building(city, building(key));
        }
    }
    // Aggregate the amenity sources checked separately, excluding the
    // Palace and Entertainment Complex already present in this control.
    for (city, grants, net, workers, route) in [
        (capital, 8, 3, 0, 300),
        (second, 12, 1, 3, 300),
        (third, 6, -1, 0, 0),
    ] {
        w.edit_city(city, |c| {
            c.luxury_amenities = grants;
            c.worked_plots = vec![PlotId::new(3365); workers];
        });
        let center = w.state().cities().get(city).unwrap().plot.index();
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == center)
            .unwrap();
        assert_eq!(row["BuildingsBuiltByType"]["BUILDING_WAT"], 1);
        assert_eq!(
            economy::city_net_amenities(r, w.state(), city),
            net,
            "{center}"
        );
        assert_eq!(
            economy::trade::city_trade_route_yields(r, w.state(), city).science,
            route
        );
        assert_eq!(
            economy::city_output_whole(r, w.state(), city)[3],
            num(&row["Science"]["243"]) as i32,
            "{center}"
        );
    }
    reyna(pair, &mut w, owner, third, second);
}

fn reyna(pair: &Value, w: &mut WorldMut<'_>, owner: PlayerId, city: CityId, receiver: CityId) {
    use c6_rules::CityState;
    let r = stock_rules();
    // Mali's 141 crosses the center, while the Maya's own 162 is exempt.
    let mali = PlayerId::new(0);
    let home = found(w, mali, 3555);
    let path = [
        3555, 3471, 3388, 3304, 3220, 3135, 3051, 2966, 2965, 2881, 2796, 2712, 2795, 2794, 2793,
        2709, 2708, 2623, 2540, 2456, 2373, 2288, 2372, 2455, 2454, 2538, 2537, 2536, 2535, 2534,
        2533, 2532, 2615, 2699, 2698, 2781, 2780, 2864, 2948, 3032, 3115, 3199, 3282, 3366, 3450,
    ]
    .map(PlotId::new);
    let trader_unit = crate::world::spawn_unit(w, mali, UnitKind::Trader, path[0], None);
    let route = w.add_trade_route(crate::state::TradeRoute {
        owner: mali,
        origin: home,
        destination: receiver,
        trader_unit,
        path: path.to_vec(),
        started_turn: 210,
        turns_remaining: 0,
    });
    for (n, kind) in [
        (2697, DistrictKind::TheaterSquare),
        (2781, DistrictKind::Aqueduct),
    ] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(w, city, ProductionItem::District { kind, plot });
    }
    for key in [
        "amphitheater",
        "museum_art",
        "workshop",
        "military_academy",
        "granary",
        "monument",
        "barracks",
        "armory",
        "arena",
    ] {
        w.add_city_building(
            city,
            r.buildings.iter().find(|d| d.key == key).unwrap().kind,
        );
    }
    w.retire_person(
        owner,
        c6_rules::great_people::actions::Legacy::FactoryProduction,
    );
    let mut p = w.player_mut(owner).unwrap();
    p.active_policies_mut().push(
        r.policies
            .iter()
            .find(|d| d.key == "third_alternative")
            .unwrap()
            .kind,
    );
    for key in ["mercantilism", "feudalism"] {
        p.insert_civic(r.civics.iter().find(|d| d.key == key).unwrap().kind);
    }
    for key in ["scientific_theory", "replaceable_parts"] {
        p.insert_tech(r.techs.iter().find(|d| d.key == key).unwrap().kind);
    }
    for t in [TechKind::Flight, TechKind::Printing, TechKind::Computers] {
        p.insert_tech(t);
    }
    // Representative envoy counts for the saved religious and cultural building grants.
    for (name, n) in [
        (CityState::VaticanCity, 6),
        (CityState::Kandy, 1),
        (CityState::Ayutthaya, 6),
        (CityState::Yerevan, 1),
    ] {
        let minor = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        w.player_mut(minor).unwrap().set_city_state(Some(name));
        w.set_met(owner, minor);
        w.add_envoys(owner, minor, n);
    }
    for (q, k) in [
        (2695, ImprovementKind::SkiResort),
        (2865, ImprovementKind::SkiResort),
        (2611, ImprovementKind::Plantation),
        (2782, ImprovementKind::Plantation),
        (2950, ImprovementKind::Plantation),
        (2778, ImprovementKind::Camp),
        (2613, ImprovementKind::Farm),
        (2783, ImprovementKind::Farm),
    ] {
        let plot = PlotId::new(q);
        w.transfer_territory(city, plot);
        let tile = &pair["end"]["plots"][q as usize];
        assert_eq!(
            tile["im"],
            format!("IMPROVEMENT_{}", r.improvement(k).key.to_uppercase())
        );
        if let Some(key) = tile["r"].as_str() {
            w.set_resource(
                plot,
                r.resources
                    .iter()
                    .find(|d| d.key.eq_ignore_ascii_case(&key[9..]))
                    .unwrap()
                    .kind,
            );
        }
        w.set_improvement(plot, k);
    }
    w.edit_city(city, |c| {
        c.luxury_amenities = 2;
        c.worked_plots = [
            2697, 2697, 2697, 2779, 2779, 2779, 2864, 2864, 2864, 2866, 2782, 2613, 2611, 2778,
            2950, 2783,
        ]
        .map(PlotId::new)
        .to_vec();
    });
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2780)
        .unwrap();
    use crate::state::works::{Authorship, Slot, Venue, Work};
    use c6_rules::{great_people::individuals, works::WorkId};
    for (key, index, creator, ordinal, turn) in [
        ("amphitheater", 0, "beatrix_potter", 0, 216),
        ("museum_art", 2, "jang_seung_eop", 1, 218),
    ] {
        let venue = Venue::Building(r.buildings.iter().find(|b| b.key == key).unwrap().kind);
        let person = individuals().find(|(_, d)| d.key == creator).unwrap().0;
        let id = WorkId { person, ordinal };
        let work = Work {
            authorship: Some(Authorship {
                id,
                origin: owner,
                turn,
            }),
            kind: id.object().unwrap().kind(),
            creator: UnitId::NONE,
            slot: Slot { city, venue, index },
            artifact: None,
            relic: None,
            movable_on: turn + if index == 2 { 10 } else { 0 },
        };
        w.edit_works(city, |works| works.push(work));
    }
    // The second Oil Power Plant lies eight hexes away. The saved
    // district has +3 range and +2 regional Production.
    let local = economy::city_output_whole(r, w.state(), city)[1];
    let source = found(w, owner, 2186);
    let plot = PlotId::new(2187);
    w.transfer_territory(source, plot);
    complete(
        w,
        source,
        ProductionItem::District {
            kind: DistrictKind::IndustrialZone,
            plot,
        },
    );
    let district = w.state().board().district(plot).unwrap();
    w.add_city_building(source, BuildingKind::Factory);
    w.add_city_building(source, BuildingKind::OilPowerPlant);
    w.edit_district(district, |d| d.extra_regional_production = 2);
    assert_eq!(economy::city_output_whole(r, w.state(), city)[1], local);
    w.edit_district(district, |d| d.extra_regional_range = 3);
    assert_eq!(economy::city_output_whole(r, w.state(), city)[1], local + 4);
    let actual = economy::city_output_whole(r, w.state(), city);
    assert_eq!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .foreign_routes_passing_through,
        1
    );
    assert_eq!(economy::city_net_amenities(r, w.state(), city), -1);
    let tourism = crate::progression::culture::city_tourism_per_turn(r, w.state(), city).unwrap();
    assert_eq!(
        [
            actual[0], actual[1], actual[2], actual[3], actual[4], actual[5], tourism
        ],
        [
            "Food",
            "Production",
            "Gold",
            "Science",
            "Culture",
            "Faith",
            "Tourism"
        ]
        .map(|k| num(&row[k]["243"]) as i32),
        "2780"
    );
    w.remove_trade_route(route);
    assert_eq!(
        economy::city_output_whole(r, w.state(), city)[2],
        actual[2] - 6
    );
}
