use super::*;
use crate::economy::{power, stockpile};
use c6_core::{BuildingKind, ResourceKind};
use c6_rules::ResourceClass;

#[test]
#[ignore = "requires the GOTM 222 pair and ratings with Buildings v10"]
fn gotm_222_strategic_balances() {
    let read = |name| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let data = &ratings["production"];
    let r = stock_rules();
    let a = PlayerId::new(0);
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.set_turn(211);
    let mut cities = Vec::new();
    for row in pair["cities"].as_array().unwrap() {
        // Seat 4 still owns the final capital at resource activation.
        let owner = if row["plot"] == 2602 {
            PlayerId::new(4)
        } else {
            a
        };
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        );
        cities.push((city, row));
    }
    let mut counts = [0; 3];
    let sites = data["sites"].as_array().unwrap();
    for &(city, row) in &cities {
        for d in row["districts"].as_array().unwrap() {
            let plot = num(&d["plot"]);
            if !sites.iter().any(|b| b[1] == plot) && ![1344, 2237, 2249, 2601].contains(&plot) {
                continue;
            }
            assert_eq!(d["complete"], true);
            let kind = r
                .districts
                .iter()
                .find(|d2| {
                    d["type"]
                        == format!(
                            "DISTRICT_{}",
                            d2.key.trim_end_matches("_square").to_uppercase()
                        )
                })
                .unwrap()
                .kind;
            let plot = PlotId::new(plot);
            w.transfer_territory(city, plot);
            economy::complete_item(&mut w, city, ProductionItem::District { kind, plot });
        }
        for b in sites.iter().filter(|b| b[0] == row["plot"]) {
            assert_eq!(b[3], 0);
            let def = r.buildings.iter().find(|d| b[2] == d.key).unwrap();
            if row["plot"] == 2180 && def.kind == BuildingKind::ResearchLab {
                economy::create_building(&mut w, city, BuildingKind::University);
                continue;
            }
            economy::create_building(&mut w, city, def.kind);
            if def
                .modifiers
                .iter()
                .any(|m| m.channel == c6_rules::Channel::StockpileCapacity)
            {
                let own = row["buildings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| *k == format!("BUILDING_{}", def.key.to_uppercase()));
                counts[if !row["founded"].is_null() {
                    0
                } else if own {
                    1
                } else {
                    2
                }] += 1;
            }
        }
        for wonder in row["wonders"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["type"] == "BUILDING_JEBEL_BARKAL")
        {
            let k = r
                .wonders
                .iter()
                .find(|d| d.key == "jebel_barkal")
                .unwrap()
                .kind;
            let plot = PlotId::new(num(&wonder["plot"]));
            w.transfer_territory(city, plot);
            w.complete_wonder(k, city, plot);
        }
    }
    assert_eq!(counts, [10, 1, 25]);
    for (index, plot) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if plot["o"] != 0 || plot["r"].is_null() {
            continue;
        }
        let Some(res) = r.resources.iter().find(|k| {
            k.class == ResourceClass::Strategic
                && plot["r"] == format!("RESOURCE_{}", k.key.to_uppercase())
        }) else {
            continue;
        };
        let site = PlotId::new(index as u32);
        let city = cities
            .iter()
            .find(|(_, row)| row["id"] == plot["oc"])
            .unwrap()
            .0;
        w.transfer_territory(city, site);
        w.set_resource(site, res.kind);
        if res.kind != ResourceKind::Uranium {
            w.player_mut(a)
                .unwrap()
                .revealed_resources
                .insert(res.kind.index());
        }
        if !plot["im"].is_null() {
            let im = r
                .improvements
                .iter()
                .find(|d| plot["im"] == format!("IMPROVEMENT_{}", d.key.to_uppercase()))
                .unwrap();
            w.set_improvement(site, im.kind);
            w.set_improvement_pillaged(site, plot["p"] == true);
        }
    }
    for u in ratings["combat"].as_array().unwrap() {
        let def = r.units.iter().find(|d| u["kind"] == d.key).unwrap();
        if def.resource_upkeep == 0 {
            continue;
        }
        assert_eq!(u["rank"], 2);
        let id = crate::world::spawn_unit(&mut w, a, def.kind, PlotId::new(num(&u["plot"])), None);
        w.edit_unit(id, |u| u.formation = c6_rules::MilitaryFormation::Army);
    }
    let extracted = stockpile::collect(&mut w, a);
    power::military_upkeep(&mut w, a);
    crate::economy::power::refresh_demand(&mut w, a);
    let deliveries = power::dispatch(&mut w, a, Some(extracted));
    w.runtime_mut().changes = Default::default();
    stockpile::check_notifications(&mut w, a);
    let events = w.runtime().notices();
    assert!(events.is_empty());
    let mut prior = w.state().climate().account(a).unwrap().clone();
    assert_eq!(prior.fuels.len(), 2);
    for fuel in &mut prior.fuels {
        let row = &data["stock"][&r.resource(fuel.resource).key];
        assert_eq!(row["turn"], fuel.turn.weighted_q8);
        assert_eq!(row["raw_turn"], fuel.turn.raw_q8);
        fuel.total.raw_q8 = num(&row["raw"]) as i32 - fuel.turn.raw_q8;
        fuel.total.weighted_q8 = num(&row["total"]) as i32 - fuel.turn.weighted_q8;
    }
    assert_eq!(
        prior.co2(r, w.state().game_speed(), false),
        pair["turns"][210]["stats"]["CO2"]
    );
    let last = cities
        .iter()
        .find(|(_, row)| row["plot"] == 2602)
        .unwrap()
        .0;
    crate::lifecycle::ownership::transfer(&mut w, last, a, 50);
    // Construction counts for the Zulu incarnation of 2180 advanced on
    // 204 and 211. The University is the Lab's prerequisite. The v10
    // demand list excludes the Lab. No payment method is recorded.
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["owner"] == 0 && c["plot"] == 2180)
        .unwrap();
    assert_eq!(
        history["BuildingsBuiltByType"],
        serde_json::json!({"BUILDING_UNIVERSITY":1, "BUILDING_RESEARCH_LAB":1})
    );
    let built = &history["BuildingsConstructed"];
    assert_eq!(
        ["203", "204", "210", "211"].map(|t| num(&built[t])),
        [5, 6, 6, 7]
    );
    let lab = cities.iter().find(|(_, c)| c["plot"] == 2180).unwrap().0;
    economy::create_building(&mut w, lab, BuildingKind::ResearchLab);
    let packed = |id| num(&cities.iter().find(|(k, _)| *k == id).unwrap().1["id"]);
    for &(city, row) in &cities {
        let plot = num(&row["plot"]);
        let oracle = &data["power"][plot.to_string()];
        let c = w.state().cities().get(city).unwrap();
        let panel = power::CityPower::current(r, w.state(), city).unwrap();
        assert_eq!(panel.free, 0);
        assert_eq!(c.ever_generated_power, oracle["ever"], "{plot}");
        let loads = panel
            .requirements
            .iter()
            .map(|&(k, n)| serde_json::json!([r.building(k.unwrap()).key, u32::from(n) * 256]))
            .collect::<Vec<_>>();
        assert_eq!(oracle["loads"], serde_json::json!(loads), "{plot}");
        let mut temp = 0;
        let mut received = vec![];
        let mut generated = vec![];
        for d in &deliveries {
            assert_eq!(d.fuel, ResourceKind::Coal);
            let amount = u32::from(d.power) * 256;
            if d.city == city {
                temp += d.power;
                received.push([packed(d.host), amount]);
            }
            if d.host == city {
                let site = c.building_plot(BuildingKind::CoalPowerPlant).unwrap();
                generated.push([
                    packed(d.city),
                    amount,
                    d.units as u32 * 256,
                    site.index() as u32,
                ]);
            }
        }
        assert_eq!(panel.temporary, temp);
        assert_eq!(oracle["received"], serde_json::json!(received), "{plot}");
        assert_eq!(oracle["generated"], serde_json::json!(generated), "{plot}");
        if oracle["last"] == 211 {
            assert_eq!(panel.last_power_notice, 211);
        }
    }
    // Closing stocks are supplied independently. There is no opening
    // inventory or transaction log for this activation.
    for d in r
        .resources
        .iter()
        .filter(|d| d.class == ResourceClass::Strategic)
    {
        w.player_mut(a).unwrap().strategic_stock[d.kind.index()] =
            num(&data["stock"][&d.key]["amount"]) as i32;
    }
    let saved: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let player = saved.players().get(a).unwrap();
    let balances = stockpile::balances(r, &saved, player);
    assert_eq!(balances.len(), 7);
    for entry in balances {
        let key = &r.resource(entry.resource).key;
        let row = &data["stock"][key];
        assert_eq!(entry.capacity - 50, row["cap_bonus"]);
        assert_eq!(entry.displayed, row["amount"]);
        assert_eq!(entry.reserved, row["reserved"]);
        assert_eq!(entry.rate.extracted * 256, row["extracted_q8"], "{key}");
        assert_eq!(entry.rate.units, row["units"], "{key}");
        assert_eq!(entry.rate.power * 256, row["power_q8"], "{key}");
        assert_eq!(entry.bonus, row["free"], "{key}");
    }
    assert_eq!(
        stockpile::accumulation(r, &saved, player)[ResourceKind::Iron.index()],
        18
    );
}

#[test]
fn gotm_222_negative_resource_rate_uses_opening_demand_in_collection_order() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    let a = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    let p = w.player_mut(a).unwrap();
    p.leader = Some(Leader::Shaka);
    p.strategic_stock[ResourceKind::Oil.index()] = 102;
    p.strategic_stock[ResourceKind::Coal.index()] = 146;
    p.unit_demand.push((ResourceKind::Oil, 12));
    p.power_fuel.push((ResourceKind::Coal, 4));
    p.extracted_resources
        .extend([(ResourceKind::Oil, 11), (ResourceKind::Coal, 3)]);
    w.runtime_mut().changes = Default::default();
    stockpile::check_notifications(&mut w, a);
    let events = w.runtime().notices();
    assert_eq!(
        events,
        [ResourceKind::Coal, ResourceKind::Oil]
            .map(|resource| { crate::Notice::NegativeResourceRate { resource } })
    );
    let p = w.player_mut(a).unwrap();
    p.extracted_resources[0].1 = 12;
    p.extracted_resources[1].1 = 4;
    w.runtime_mut().changes = Default::default();
    stockpile::check_notifications(&mut w, a);
    let events = w.runtime().notices();
    assert!(events.is_empty());
}
