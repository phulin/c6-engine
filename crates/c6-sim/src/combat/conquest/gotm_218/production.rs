//! The only empty submitted queue retains the Water Park as previous
//! production. Its exact turn and the pre-completion credit are controls.
use super::*;
use c6_state::{PreviousProduction as Previous, ProductionItem as Item, ProductionOrder, WorldMut};

fn enqueue(w: &mut WorldMut<'_>, city: c6_core::CityId, item: Item) {
    let (r, _) = stock_rules();
    let s = w.state();
    economy::can_produce(r, s, city, item).unwrap();
    let cost = economy::city_production_cost_hundredths(r, s, s.cities().get(city).unwrap(), item);
    economy::queue::place_order(
        r,
        w,
        city,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        true,
    );
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_water_park_after_tax_and_before_growth() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    let city = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 1105 && c["owner"] == 0)
        .unwrap();
    assert_eq!(city["DistrictsConstructed"]["137"], 3);
    assert_eq!(city["DistrictsConstructed"]["138"], 4);
    assert_eq!(city["Production"]["147"], 15);
    assert_eq!(pair["turns"][146]["stats"]["DistrictsConstructed"], 1);
    let site = pair["end"]["sites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["plot"] == 1272)
        .unwrap();
    assert_eq!(site["city"], city["id"]);
    assert_eq!(site["type"], "DISTRICT_WATER_ENTERTAINMENT_COMPLEX");
    assert_eq!(site["complete"], true);

    let (r, ids) = stock_rules();
    let owner = PlayerId::new(0);
    let kind = r
        .districts
        .iter()
        .find(|d| d.key == "water_entertainment_complex")
        .unwrap()
        .kind;
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(owner);
    w.set_turn(147);
    let id = lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(1105),
        String::new(),
    );
    let plot = PlotId::new(1272);
    w.claim_plot_for_city(id, plot);
    w.set_terrain(plot, Terrain::Coast, false);
    w.player_mut(owner)
        .unwrap()
        .complete_civic(r.district(kind).prereq_civic.unwrap());
    let item = Item::District { kind, plot };
    enqueue(&mut w, id, item);
    w.edit_city(id, |c| c.queue[0].progress = c.queue[0].cost - 100);
    let rt = SimRuntime::rebuild(w.state());
    let before = economy::city_net_amenities(r, w.state(), id);
    let f = economy::power::forecast(r, ids, w.state(), &rt, owner, None).unwrap();
    let previous = Some(Previous::District(kind));
    assert_eq!(f.activation[0].previous_production, previous);
    assert_eq!(f.gold_budget.districts - f.opening.tax.districts, 100);
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        None
    );
    assert_eq!(
        economy::settle_city_activation(r, &mut w, &rt, id),
        Some(item)
    );
    assert_eq!(economy::city_net_amenities(r, w.state(), id), before + 1);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!(c.previous_production, previous);
    assert_eq!(
        economy::treasury::gold_budget(r, ids, w.state(), owner).districts,
        100
    );
    let mut restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut w = restored.world_mut(&mut log);
    let district = w.state().board().district(plot).unwrap();
    w.damage_district(r, district);
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
    let repair = Item::RepairDistrict(district);
    enqueue(&mut w, id, repair);
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        None
    );
    let cost = w.state().cities().get(id).unwrap().queue[0].cost;
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        economy::credit_production(r, &mut w, &rt, id, cost),
        Some(repair)
    );
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
}

#[test]
fn gotm_218_previous_production_persists_through_successor_and_purchase() {
    let (r, ids) = stock_rules();
    let owner = PlayerId::new(0);
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(owner);
    let id = lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(3350),
        String::new(),
    );
    w.player_mut(owner).unwrap().complete_tech(ids.pottery);
    let monument = Item::Building(ids.monument);
    let granary = Item::Building(ids.granary);
    enqueue(&mut w, id, monument);
    enqueue(&mut w, id, granary);
    let rt = SimRuntime::rebuild(w.state());
    let credit = |w: &mut WorldMut<'_>, gain| economy::credit_production(r, w, &rt, id, gain);
    assert_eq!(
        credit(&mut w, r.building(ids.monument).cost * 100),
        Some(monument)
    );
    let previous = Some(Previous::Building(ids.monument));
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
    assert_eq!(credit(&mut w, 100), None);
    economy::purchase(r, &mut w, &rt, id, granary);
    assert!(w.state().cities().get(id).unwrap().queue.is_empty());
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
    assert_eq!(credit(&mut w, 100), None);
    enqueue(&mut w, id, Item::Unit(ids.warrior));
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        None
    );
}
