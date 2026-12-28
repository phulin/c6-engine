//! Only the first three cities draw power in this control. The inventories,
//! suzerainty and absence of other fuel use are inputs.
use super::*;
use crate::economy::power;

pub(super) fn industry(pair: &Value, w: &mut WorldMut<'_>, capital: CityId) {
    let (r, i) = stock_rules();
    let records = &pair["cities"];
    let cities = [capital, found(w, &records[1]), found(w, &records[2])];
    let zone = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(i.industrial_zone);
    for n in 0..2 {
        districts::complete(w, cities[n], &records[n], zone, [3424, 3592][n]);
        w.add_city_building(cities[n], i.workshop);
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
    w.set_resource(deposit, i.coal);
    w.set_improvement(deposit, i.mine);
    w.player_mut(A)
        .unwrap()
        .insert_tech(r.resource(i.coal).reveal_tech.unwrap());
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
                    "BUILDING_FACTORY" => i.factory,
                    "BUILDING_WORKSHOP" => i.workshop,
                    "BUILDING_COAL_POWER_PLANT" => i.coal_plant,
                    _ => continue,
                };
                w.add_city_building(city, b);
            }
        }
        let before = w.state().players().get(A).unwrap().ages.era_score;
        let deliveries = dispatch(pair, w, t);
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
            assert_eq!(deliveries[0].fuel, i.coal);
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
    let (r, i) = stock_rules();
    assert_eq!(w.state().turn(), t);
    crate::climate::reset_consumption(w, A);
    let extracted = economy::stockpile::collect(r, w, A);
    assert_eq!(extracted[i.coal.index()], 3);
    power::military_upkeep(r, w, A);
    let deliveries = power::dispatch(r, w, A, Some(extracted));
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
        assert_eq!(s.players().get(A).unwrap().power_fuel, [(i.coal, 2)]);
        // Yi's direct grant starts after retirement and does not
        // count toward the Mine extraction used for plant priority.
        assert_eq!(
            s.players().get(A).unwrap().strategic_amount(i.coal),
            50 + i32::from(t >= 160)
        );
        let fuel = &s.climate().account(A).unwrap().fuels[0];
        assert_eq!((fuel.turn.raw_q8, fuel.turn.weighted_q8), (768, 640));
    }
    economy::stockpile::trim(r, w, A);
    if t >= 151 {
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_amount(i.coal),
            50
        );
    }
    deliveries
}
