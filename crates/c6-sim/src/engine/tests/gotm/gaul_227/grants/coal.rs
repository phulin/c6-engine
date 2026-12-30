//! Only the first three cities draw power in this control. The inventories,
//! suzerainty and absence of other fuel use are inputs.
use super::*;
use crate::economy::power;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind};

pub(super) fn industry(pair: &Value, w: &mut WorldMut<'_>, capital: CityId) {
    let r = stock_rules();
    let records = &pair["cities"];
    let cities = [capital, found(w, &records[1]), found(w, &records[2])];
    let zone = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    for n in 0..2 {
        districts::complete(w, cities[n], &records[n], zone, [3424, 3592][n]);
        w.add_city_building(cities[n], BuildingKind::Workshop);
    }
    let mexico = minor(w, CityState::MexicoCity);
    w.add_envoys(A, mexico, 3);
    assert_eq!(
        w.state()
            .board()
            .geometry()
            .distance(PlotId::new(3424), PlotId::new(2924)),
        7
    );
    // The deposit and final ownership are recorded. Supply an operating
    // Mine from the first collection, with no opening stock.
    let deposit = PlotId::new(2672);
    assert_eq!(pair["start"]["plots"][2672]["r"], "RESOURCE_COAL");
    assert_eq!(pair["end"]["plots"][2672]["im"], "IMPROVEMENT_MINE");
    assert_eq!(pair["end"]["plots"][2672]["oc"], records[2]["id"]);
    w.transfer_territory(cities[2], deposit);
    w.set_resource(deposit, ResourceKind::Coal);
    w.set_improvement(deposit, ImprovementKind::Mine);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(r.resource(ResourceKind::Coal).reveal_tech.unwrap().index());
    for t in 130..159 {
        w.set_turn(t);
        if t == 142 {
            // Assume the earlier district was the Diplomatic Quarter.
            let districts = &report(pair, &records[2])["DistrictsConstructed"];
            assert_eq!(districts["142"], 4);
            assert_eq!(districts["143"], 5);
            districts::complete(w, cities[2], &records[2], zone, 2757);
        }
        for (n, &city) in cities.iter().enumerate() {
            let counts = &report(pair, &records[n])["BuildingsConstructed"];
            let start = num(&counts[t.to_string()]) as usize;
            let end = num(&counts[(t + 1).to_string()]) as usize;
            for index in start..end {
                let b = match records[n]["building_keys"][index].as_str().unwrap() {
                    "BUILDING_FACTORY" => BuildingKind::Factory,
                    "BUILDING_WORKSHOP" => BuildingKind::Workshop,
                    "BUILDING_COAL_POWER_PLANT" => BuildingKind::CoalPowerPlant,
                    _ => continue,
                };
                w.add_city_building(city, b);
            }
        }
        let before = w.state().players().get(A).unwrap().ages.era_score;
        let deliveries = dispatch(pair, w, t);
        for (n, first) in [133, 134, 0].into_iter().enumerate() {
            let notice = w.state().cities().get(cities[n]).unwrap().last_power_notice;
            assert_eq!(notice, if t < first { 0 } else { first });
            if t == 158 {
                assert_eq!(
                    pair["city_power"][num(&records[n]["plot"]).to_string()][4],
                    notice
                );
            }
        }
        let after = w.state().players().get(A).unwrap().ages.era_score;
        if t == 137 {
            let moment = pair["gaul_moments"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["kind"] == "MOMENT_CITY_POWER_GENERATED_FROM_RESOURCE_FIRST_IN_WORLD")
                .unwrap();
            assert_eq!(moment["turn"], t);
            assert_eq!(moment["score"], after - before);
            let first = w.state().cities().get(deliveries[0].city).unwrap();
            assert_eq!(
                first.plot,
                PlotId::new(num(&moment["x"]) + 84 * num(&moment["y"]))
            );
            assert_eq!(deliveries[0].fuel, ResourceKind::Coal);
            assert_eq!(moment["extra"][0][1], 41); // XP2 RESOURCE_COAL
        } else {
            assert_eq!(after, before);
        }
        let loads = match t {
            130..=136 => 0,
            137..=151 => 2,
            _ => 3,
        };
        assert_eq!(deliveries.len(), loads);
        for (n, d) in deliveries.iter().enumerate() {
            assert_eq!(
                (d.city, d.host, d.power, d.units),
                (cities[n], capital, 2, i32::from(n != 1))
            );
        }
    }
}

pub(super) fn dispatch(pair: &Value, w: &mut WorldMut<'_>, t: u32) -> Vec<power::Delivery> {
    let r = stock_rules();
    assert_eq!(w.state().turn(), t);
    crate::climate::reset_consumption(w, A);
    let extracted = economy::stockpile::collect(w, A);
    assert_eq!(extracted[ResourceKind::Coal.index()], 3);
    power::military_upkeep(w, A);
    crate::economy::power::refresh_demand(w, A);
    let deliveries = power::dispatch(w, A, Some(extracted));
    let s = w.state();
    let total = s
        .climate()
        .account(A)
        .map_or(0, |a| a.co2(r, s.game_speed(), false));
    assert_eq!(
        pair["turns"][t as usize]["stats"]["CO2"],
        total,
        "report {}",
        t + 1
    );
    if t >= 159 {
        assert_eq!(
            s.players().get(A).unwrap().power_fuel,
            [(ResourceKind::Coal, 2)]
        );
        // Yi's direct grant starts after retirement and does not
        // count toward the Mine extraction used for plant priority.
        assert_eq!(
            s.players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Coal),
            50 + i32::from(t >= 160)
        );
        let fuel = &s.climate().account(A).unwrap().fuels[0];
        assert_eq!((fuel.turn.raw_q8, fuel.turn.weighted_q8), (768, 640));
    }
    economy::stockpile::trim(w, A);
    if t >= 151 {
        assert_eq!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Coal),
            50
        );
    }
    deliveries
}

// Supply the later districts and purchases without reconstructing orders.
// Only consumers and producers are included. The acquired center stands
// in for the transfer tested separately on this pair.
pub(super) fn labs(pair: &Value, w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let records = &pair["cities"];
    let mut cities = w.state().players().get(A).unwrap().cities.clone();
    for n in 3..8 {
        cities.push(found(w, &records[n]));
    }
    w.set_turn(145);
    cities.push(crate::lifecycle::apply_found_city(
        w,
        A,
        UnitId::NONE,
        PlotId::new(2675),
        String::new(),
    ));
    let zone = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    for (n, site) in [3344, 3590, 2670, 3262, 3290, 3879, 3547, 3588, 2759]
        .into_iter()
        .enumerate()
    {
        districts::complete(w, cities[n], &records[n], DistrictKind::Campus, site);
    }
    for (n, site) in [(3, 3093), (4, 3117), (6, 3458), (7, 3753), (8, 2841)] {
        districts::complete(w, cities[n], &records[n], zone, site);
    }
    for (n, site) in [(0, 3173), (2, 3006)] {
        districts::complete(w, cities[n], &records[n], DistrictKind::TheaterSquare, site);
    }
    // Four more surviving deposits. Completion dates and stock are
    // unknown. Keep Oil unavailable and do not assume a Tank payment.
    for (n, site) in [(1, 3676), (4, 3457), (5, 4129), (7, 3754)] {
        assert_eq!(pair["end"]["plots"][site]["oc"], records[n]["id"]);
        assert_eq!(pair["end"]["plots"][site]["r"], "RESOURCE_COAL");
        assert_eq!(pair["end"]["plots"][site]["im"], "IMPROVEMENT_MINE");
        let plot = PlotId::new(site as u32);
        w.transfer_territory(cities[n], plot);
        w.set_resource(plot, ResourceKind::Coal);
        w.set_improvement(plot, ImprovementKind::Mine);
    }
    let broadcast = r
        .buildings
        .iter()
        .find(|b| b.key == "broadcast_center")
        .unwrap()
        .kind;
    for t in 167..=191 {
        w.set_turn(t);
        crate::climate::reset_consumption(w, A);
        let extracted = economy::stockpile::collect(w, A);
        assert_eq!(extracted[ResourceKind::Coal.index()], 15);
        power::military_upkeep(w, A);
        // The market and lab histories at 2675 are not chronological.
        // Its Science first rises from 19 to 33 in the 168 report.
        let mut late = Vec::new();
        for (n, &city) in cities.iter().enumerate() {
            let counts = &report(pair, &records[n])["BuildingsConstructed"];
            let start = num(&counts[t.to_string()]) as usize;
            let end = num(&counts[(t + 1).to_string()]) as usize;
            for index in start..end {
                let b = match records[n]["building_keys"][index].as_str().unwrap() {
                    "BUILDING_WORKSHOP" => BuildingKind::Workshop,
                    "BUILDING_FACTORY" => BuildingKind::Factory,
                    "BUILDING_COAL_POWER_PLANT" => BuildingKind::CoalPowerPlant,
                    "BUILDING_FOSSIL_FUEL_POWER_PLANT" => BuildingKind::OilPowerPlant,
                    "BUILDING_BROADCAST_CENTER" => broadcast,
                    "BUILDING_RESEARCH_LAB" => BuildingKind::ResearchLab,
                    "BUILDING_MARKET" if n == 8 => BuildingKind::ResearchLab,
                    _ => continue,
                };
                if t > 168 {
                    economy::create_building(w, city, b);
                } else {
                    late.push((city, b));
                }
            }
        }
        crate::economy::power::refresh_demand(w, A);
        let deliveries = power::dispatch(w, A, Some(extracted));
        let fuel = match t {
            167 => 2,
            168 => 5,
            169 => 6,
            170 => 8,
            171..=173 => 9,
            174..=181 => 11,
            182..=186 => 12,
            187..=189 => 13,
            190 => 12,
            _ => 13,
        };
        assert_eq!(
            deliveries.iter().map(|d| d.units).sum::<i32>(),
            fuel,
            "dispatch {t}"
        );
        let s = w.state();
        assert_eq!(
            pair["turns"][t as usize]["stats"]["CO2"],
            s.climate()
                .account(A)
                .unwrap()
                .co2(r, s.game_speed(), false),
            "dispatch {t}"
        );
        economy::stockpile::trim(w, A);
        for (city, b) in late {
            economy::create_building(w, city, b);
        }
        if t == 189 {
            let m = pair["gaul_moments"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| {
                    m["kind"] == "MOMENT_IMPROVEMENT_CONSTRUCTED_RENEWABLE_ENERGY_FIRST_IN_WORLD"
                })
                .unwrap();
            assert_eq!(m["turn"], t);
            let plot = num(&m["x"]) + 84 * num(&m["y"]);
            assert_eq!(
                pair["end"]["plots"][plot as usize]["im"],
                "IMPROVEMENT_SOLAR_FARM"
            );
            let solar = r
                .improvements
                .iter()
                .find(|d| d.key == "solar_farm")
                .unwrap()
                .kind;
            w.transfer_territory(cities[8], PlotId::new(plot));
            w.set_improvement(PlotId::new(plot), solar);
        }
    }
}
