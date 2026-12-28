use super::*;
use crate::economy::power;
use c6_rules::GovernorPromotion::*;

fn solar() -> c6_core::ImprovementKind {
    stock_rules()
        .0
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind
}

pub(super) fn check(pair: &Value, mut s: GameState, owner: PlayerId, cities: [CityId; 6]) {
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_turn(242);
    let [capital, second, third, fifth, sixth, eighth] = cities;
    for (city, n) in [(capital, 3116), (second, 3702), (fifth, 2617)] {
        let plot = PlotId::new(n);
        w.transfer_territory(city, plot);
        complete(
            &mut w,
            city,
            ProductionItem::District {
                kind: i.industrial_zone,
                plot,
            },
        );
    }
    let building = |key: &str| r.buildings.iter().find(|d| d.key == key).unwrap().kind;
    for city in [capital, second, third, fifth] {
        w.add_city_building(city, i.factory);
        w.add_city_building(city, building("broadcast_center"));
    }
    w.add_city_building(second, building("stock_exchange"));
    for city in [second, third] {
        w.add_city_building(city, i.coal_plant);
    }
    w.add_city_building(capital, i.oil_plant);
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
    w.player_mut(owner).unwrap().strategic_stock_mut()[i.coal.index()] = 5;
    let deliveries = power::dispatch(r, &mut w, owner, None);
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
    // Supplied swap at the two saved sites. The donor's other Solar
    // Farm alone cannot keep its Lab running.
    let p = PlotId::new(2363);
    w.transfer_territory(fifth, PlotId::new(2447));
    assert!(!w.state().cities().get(fifth).unwrap().ever_generated_power);
    economy::citizens::swap(r, w.state(), owner, fifth, p)
        .unwrap()
        .apply(r, &mut w);
    assert!(w.state().cities().get(fifth).unwrap().ever_generated_power);
    assert!(!power::fully_powered(
        r,
        w.state(),
        w.state().cities().get(sixth).unwrap()
    ));
}

#[test]
fn annexing_damaged_solar_attaches_power_before_repair_and_releases_it_on_pillage() {
    let (r, i) = stock_rules();
    let (mut s, city, _) = policy_cities();
    let owner = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let other = found(&mut w, owner, 59);
    let plot = PlotId::new(57);
    w.transfer_territory(other, plot);
    w.set_improvement(plot, solar());
    w.set_improvement_pillaged(plot, true);
    w.add_city_building(city, i.research_lab);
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
        .apply(r, &mut w);
    assert!(w.state().board().is_improvement_pillaged(plot));
    assert_eq!(read(w.state()), (2, false, true));
    w.set_improvement_pillaged(plot, false);
    assert_eq!(read(w.state()), (4, true, true));
    w.set_improvement_pillaged(plot, true);
    assert_eq!(read(w.state()), (0, false, true));
    w.set_improvement_pillaged(plot, false);
    assert_eq!(read(w.state()), (2, false, true));
}
