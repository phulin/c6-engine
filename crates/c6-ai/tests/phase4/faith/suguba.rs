use super::*;
use c6_state::ProductionItem::Unit as Train;

fn mali(w: &mut WorldMut<'_>) -> CityId {
    let (r, i) = stock_rules();
    let leader = Some(Leader::MansaMusa);
    let kind = r.leader(leader).unwrap().district(i.commercial_hub);
    let mut p = w.player_mut(A).unwrap();
    p.set_leader(leader);
    p.unique_districts_mut().insert(kind.index());
    p.insert_tech(i.currency);
    p.set_faith(19_000);
    let city = found(w, A, 2);
    found(w, B, 18);
    economy::complete_item(
        r,
        w,
        &SimRuntime::rebuild(w.state()),
        city,
        District {
            kind,
            plot: plot(3),
        },
    );
    city
}

// GOTM 226 submission 785829 has a Market in each of Mali's 13 finished
// Sugubas. Isolate the pre-Market quote without assuming a payment method.
#[test]
fn market_needs_no_religion_and_discounts_both_currencies() {
    let i = stock_rules().1;
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| (mali(w), found(w, A, 9)));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.gold_purchase_cost(city, Building(i.market)), Some(38_000));
    assert_eq!(v.faith_building_cost(city, i.market), Some(19_000));
    assert_eq!(v.faith_building_cost(city, i.monument), None);
    assert_eq!(v.gold_purchase_cost(city, Train(i.warrior)), Some(12_500));
    assert_eq!(v.gold_purchase_cost(city, Train(i.builder)), Some(16_000));
    assert_eq!(v.gold_purchase_cost(other, Train(i.builder)), Some(20_000));
    let mut snapshot = sim.snapshot();
    let district = snapshot.board().district(plot(3)).unwrap();
    snapshot
        .world_mut(&mut DeltaLog::new())
        .damage_district(stock_rules().0, district);
    let damaged = Simulator::from_snapshot(snapshot);
    let v = PlayerView::from_simulator(&damaged, A).unwrap();
    assert_eq!(v.gold_purchase_cost(city, Train(i.builder)), Some(20_000));
    sim.execute(
        A,
        Command::City(CityOrder::PurchaseBuildingFaith {
            city,
            building: i.market,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(i.market)
    );
}

#[test]
fn district_discount_adds_to_government_before_rounding() {
    let (r, i) = stock_rules();
    for (promotion, government, multiplier) in [
        (Title::DivineArchitect, "theocracy", 2),
        (Title::Contractor, "democracy", 4),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = mali(w);
            w.edit_city(city, |c| c.population = 4);
            w.player_mut(A).unwrap().insert_tech(i.writing);
            set_gov(w, government);
            title(w, city, promotion, 5);
            city
        });
        let item = District {
            kind: i.campus,
            plot: plot(1),
        };
        let base = economy::production_cost_hundredths(r, sim.state(), A, item) / 100;
        let expected = i64::from(base) * multiplier * 65 / 100 / 5 * 500;
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let cost = if promotion == Title::DivineArchitect {
            v.faith_district_cost(city, i.campus, plot(1))
        } else {
            v.gold_purchase_cost(city, item)
        };
        assert_eq!(cost, Some(expected));
    }
}
