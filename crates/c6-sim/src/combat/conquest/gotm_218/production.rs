//! The only empty submitted queue retains the Water Park as previous
//! production. Its exact turn and the pre-completion credit are controls.
use super::*;
use crate::WorldMut;
use crate::state::{PreviousProduction as Previous, ProductionItem as Item, ProductionOrder};
use c6_core::{BuildingKind, GovernmentKind, UnitKind};

fn enqueue(w: &mut WorldMut<'_>, city: c6_core::CityId, item: Item) {
    let r = stock_rules();
    let s = w.state();
    economy::can_produce(r, s, city, item).unwrap();
    let cost = economy::city_production_cost_hundredths(r, s, s.cities().get(city).unwrap(), item);
    economy::queue::place_order(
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

    let r = stock_rules();
    let owner = PlayerId::new(0);
    let kind = r
        .available_districts()
        .find(|d| d.key == "water_entertainment_complex")
        .unwrap()
        .kind;
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(owner);
    w.set_turn(147);
    let id = lifecycle::apply_found_city(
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
    let f =
        economy::power::forecast(crate::World::from_parts(r, w.state(), &rt), owner, None).unwrap();
    let previous = Some(Previous::District(kind));
    assert_eq!(f.activation[0].previous_production, previous);
    assert_eq!(f.gold_budget.districts - f.opening.tax.districts, 100);
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        None
    );
    assert_eq!(economy::settle_city_activation(&mut w, id), Some(item));
    assert_eq!(economy::city_net_amenities(r, w.state(), id), before + 1);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!(c.previous_production, previous);
    assert_eq!(
        economy::treasury::gold_budget(r, w.state(), owner).districts,
        100
    );
    let mut restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut w = restored.world_mut(&mut context);
    let district = w.state().board().district(plot).unwrap();
    w.edit_district(district, |d| d.pillaged = true);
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
    assert_eq!(economy::credit_production(&mut w, id, cost), Some(repair));
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
}

#[test]
fn gotm_218_previous_production_persists_through_successor_and_purchase() {
    let r = stock_rules();
    let owner = PlayerId::new(0);
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(owner);
    let id = lifecycle::apply_found_city(
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(3350),
        String::new(),
    );
    w.player_mut(owner)
        .unwrap()
        .complete_tech(c6_core::TechKind::Pottery);
    let monument = Item::Building(BuildingKind::Monument);
    let granary = Item::Building(BuildingKind::Granary);
    enqueue(&mut w, id, monument);
    enqueue(&mut w, id, granary);
    let credit = |w: &mut WorldMut<'_>, gain| economy::credit_production(w, id, gain);
    assert_eq!(
        credit(&mut w, r.building(BuildingKind::Monument).cost * 100),
        Some(monument)
    );
    let previous = Some(Previous::Building(BuildingKind::Monument));
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
    assert_eq!(credit(&mut w, 100), None);
    economy::purchase(&mut w, id, granary);
    assert!(w.state().cities().get(id).unwrap().queue.is_empty());
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        previous
    );
    assert_eq!(credit(&mut w, 100), None);
    enqueue(&mut w, id, Item::Unit(UnitKind::Warrior));
    assert_eq!(
        w.state().cities().get(id).unwrap().previous_production,
        None
    );
}

#[test]
fn gotm_218_builder_production_after_ilkum_and_public_works() {
    use crate::progression::government;
    let r = stock_rules();
    let owner = PlayerId::new(0);
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = lifecycle::apply_found_city(
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(3733),
        String::new(),
    );
    let policy = |key| r.policies.iter().find(|d| d.key == key).unwrap();
    // The submitted cost is 198. The summary's 55 training credits
    // include other events and cannot establish each purchase.
    let p = w.player_mut(owner).unwrap();
    for _ in 0..37 {
        p.record_training(UnitKind::Builder);
    }
    let ilkum = policy("ilkum");
    p.active_policies_mut().push(ilkum.kind);
    p.civics.insert(ilkum.obsolete_civic.unwrap().index());
    assert!(government::expire_policies(&mut w, owner));
    assert!(!government::expire_policies(&mut w, owner));
    let item = Item::Unit(UnitKind::Builder);
    enqueue(&mut w, home, item);
    let public = policy("public_works");
    let p = w.player_mut(owner).unwrap();
    p.civics.insert(public.prereq_civic.unwrap().index());
    p.active_policies_mut().push(public.kind);
    // A government change clears the old slot even if it can restore it.
    let credit = |w: &mut WorldMut<'_>, expected| {
        economy::credit_production(w, home, 100);
        let order = w
            .state()
            .cities()
            .get(home)
            .unwrap()
            .active_order()
            .unwrap();
        assert_eq!(order.cost, 19800);
        assert_eq!(
            order.progress * 64 + i32::from(order.fraction),
            expected * 25
        );
    };
    let branch = serde_json::to_vec(w.state()).unwrap();
    credit(&mut w, 331);
    government::adopt(&mut w, owner, GovernmentKind::MerchantRepublic);
    assert!(
        w.state()
            .players()
            .get(owner)
            .unwrap()
            .has_policy(public.kind)
    );
    // BuildSlots preserves the card but does not reattach its +30%.
    credit(&mut w, 331 + 254);
    // Independent branch: remove the second card without restoring it.
    let mut s: GameState = serde_json::from_slice(&branch).unwrap();
    let mut w = s.world_mut(&mut context);
    government::retract_policy_modifiers(&mut w, owner, public.kind);
    w.player_mut(owner).unwrap().remove_policy(0);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    let p = w.state().players().get(owner).unwrap();
    for unit in &r.units {
        assert_eq!(
            p.unit_production_rounding_q8(unit.kind),
            if unit.kind == UnitKind::Builder {
                -2
            } else {
                0
            }
        );
    }
    assert_eq!(
        economy::production_turns(
            r,
            w.state(),
            w.state().cities().get(home).unwrap(),
            item,
            9900
        ),
        Some(3)
    );
    credit(&mut w, 254);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_builder_inventory_across_pyramids_transfer() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    let plots = &pair["end"]["plots"];
    assert_eq!(plots[3048]["wonder_type"], "BUILDING_PYRAMIDS");
    assert_eq!(plots[3506]["im"], "IMPROVEMENT_LUMBER_MILL");
    assert_eq!(pair["totals"]["UnitsTrainedByType"]["UNIT_BUILDER"], 55);
    let r = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b, source] = [0, 2, 6].map(PlayerId::new);
    for _ in 2..=6 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            84 * 54,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
    }
    let p = PlotId::new;
    for (owner, plot) in [(a, 3733), (b, 2543)] {
        lifecycle::apply_found_city(&mut w, owner, UnitId::NONE, p(plot), String::new());
    }
    w.player_mut(a)
        .unwrap()
        .set_government(GovernmentKind::MerchantRepublic);
    w.player_mut(b)
        .unwrap()
        .set_government(GovernmentKind::Oligarchy);
    let city = lifecycle::apply_found_city(&mut w, b, UnitId::NONE, p(2880), String::new());
    w.claim_plot_for_city(city, p(3048));
    w.complete_wonder(c6_core::WonderKind::Pyramids, city, p(3048));
    let outgoing = world::spawn_unit(&mut w, b, UnitKind::Builder, p(2543), None);
    w.edit_unit(outgoing, |u| u.charges = 2);
    let exhausted = world::spawn_unit(&mut w, b, UnitKind::Builder, p(2544), None);
    w.edit_unit(exhausted, |u| u.charges = 1);
    // Control the unknown order by capturing before the wonder. The
    // predecessor's two charges overwrite the fresh unit's base three.
    let captor = world::spawn_unit(&mut w, a, UnitKind::Warrior, p(3505), None);
    let old = world::spawn_unit(&mut w, source, UnitKind::Builder, p(3506), None);
    w.edit_unit(old, |u| u.charges = 2);
    let prize = crate::movement::capture::replace(&mut w, captor, old).unwrap();
    assert_eq!(w.state().units().get(prize).unwrap().charges, 2);
    // For the other survivors back out one charge from each v28 record.
    // No earlier inventories or individual expenditures were recorded.
    let mut builders = vec![(prize, 3)];
    for (plot, charges) in [
        (2904usize, 3),
        (3379, 5),
        (2229, 2),
        (3400, 5),
        (3600, 2),
        (3568, 4),
        (2650, 4),
        (3433, 2),
        (3314, 3),
        (3647, 5),
        (3567, 2),
        (1860, 4),
        (2736, 3),
        (3149, 3),
        (2570, 2),
        (3637, 5),
    ] {
        if plots[plot]["w"] == true {
            w.set_terrain(p(plot as u32), Terrain::Coast, false);
        }
        let id = world::spawn_unit(&mut w, a, UnitKind::Builder, p(plot as u32), None);
        w.edit_unit(id, |u| {
            u.charges = charges - 1;
            u.embarked = plots[plot]["w"] == true;
        });
        builders.push((id, charges));
    }
    lifecycle::ownership::transfer(&mut w, city, a, 50);
    let s = w.state();
    assert_eq!(s.captured_from(prize), Some(source));
    assert_eq!(s.players().get(a).unwrap().units.len(), 18);
    assert_eq!(s.units().get(outgoing).unwrap().charges, 1);
    assert!(s.units().get(exhausted).is_none());
    let mut total = 0;
    for (id, charges) in builders {
        let u = s.units().get(id).unwrap();
        assert_eq!(u.charges, charges);
        total += u.charges;
    }
    assert_eq!(total, 57);
    let late = world::spawn_unit(&mut w, source, UnitKind::Builder, p(3507), None);
    let late = crate::movement::capture::replace(&mut w, captor, late).unwrap();
    assert_eq!(w.state().units().get(late).unwrap().charges, 3);
}
