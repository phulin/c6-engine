use super::*;
use c6_state::{ProductionItem as Item, ProductionOrder, WorldMut};

#[test]
#[ignore = "requires the submitted capital production accounts from opening_218.py"]
fn gotm_218_opening_aquarium_balance() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let balances = &pair["capital_progress_q8"];
    assert_eq!(balances, &serde_json::json!([242580, 60671]));
    let capital = &pair["cities"][0];
    assert_eq!(capital["plot"], 3733);
    assert!(
        capital["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "BUILDING_FERRIS_WHEEL")
    );
    assert!(
        !capital["buildings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "BUILDING_AQUARIUM")
    );
    assert_eq!(
        pair["end"]["plots"][3814]["wonder_type"],
        "BUILDING_CRISTO_REDENTOR"
    );
    let (r, ids) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(0);
    w.set_active_player(owner);
    w.set_turn(147);
    let id = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(3733),
        String::new(),
    );
    let aquarium = r.buildings.iter().find(|d| d.key == "aquarium").unwrap();
    let cristo = r
        .wonders
        .iter()
        .find(|d| d.key == "cristo_redentor")
        .unwrap();
    let park = PlotId::new(3818);
    let plot = PlotId::new(3814);
    for site in [park, plot] {
        w.claim_plot_for_city(id, site);
    }
    for civic in [aquarium.prereq_civic, cristo.prereq_civic] {
        w.player_mut(owner).unwrap().complete_civic(civic.unwrap());
    }
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        id,
        Item::District {
            kind: aquarium.district,
            plot: park,
        },
    );
    w.add_city_building(id, aquarium.prereq_building.unwrap());
    let building = Item::Building(aquarium.kind);
    let wonder = Item::Wonder {
        kind: cristo.kind,
        plot,
    };
    let select = |w: &mut WorldMut<'_>, item| {
        let s = w.state();
        economy::can_produce(r, s, id, item).unwrap();
        let cost =
            economy::city_production_cost_hundredths(r, s, s.cities().get(id).unwrap(), item);
        economy::queue::place_order(
            r,
            w,
            id,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
    };
    // Seed the two recorded accounts. The switch date and payments are unknown.
    for (item, ticks) in [(building, num(&balances[1])), (wonder, num(&balances[0]))] {
        select(&mut w, item);
        w.edit_city(id, |c| {
            assert_eq!(c.queue[0].item, item);
            c.queue[0].progress = (ticks * 25 / 64) as i32;
            c.queue[0].fraction = (ticks * 25 % 64) as u8;
        });
    }
    let progress = |s: &GameState| {
        economy::building_progress_q8(r, s, s.cities().get(id).unwrap(), aquarium.kind)
    };
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(progress(&restored), 60671);
    // Alternate continuations, neither recorded by the submission.
    select(&mut w, building);
    let order = w.state().cities().get(id).unwrap().queue[0];
    assert_eq!(order.item, building);
    assert_eq!(order.progress * 64 + i32::from(order.fraction), 60671 * 25);
    let mut w = restored.world_mut(&mut log);
    let rt = SimRuntime::rebuild(w.state());
    economy::purchase(r, &mut w, &rt, id, building);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.has_operating_building(aquarium.kind));
    assert_eq!(c.queue[0].item, wonder);
    assert_eq!(
        c.queue[0].progress * 64 + i32::from(c.queue[0].fraction),
        242580 * 25
    );
    assert_eq!(progress(w.state()), 60671);
    assert_eq!(c.production_overflow, 0);
    w.pillage_building(id, aquarium.kind);
    assert_eq!(progress(w.state()), 270 * 256);
    assert!(w.state().cities().get(id).unwrap().suspended.is_empty());
}
