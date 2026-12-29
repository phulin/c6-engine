//! GOTM 226. Run with C6_GOTM_JSON pointing at the 782811 / 785829 extraction.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::Difficulty;

// PolicyEnacted gives the incoming policy. Supply its slot in this
// partial lineup. It does not identify the card that was displaced.
fn recorded_policy(w: &mut c6_state::WorldMut<'_>, key: &str, replace: Option<&str>) {
    let policy = |key: &str| {
        stock_rules()
            .0
            .policies
            .iter()
            .find(|p| p.key == key)
            .unwrap()
            .kind
    };
    let mut p = w.player_mut(PlayerId::new(0)).unwrap();
    if let Some(previous) = replace {
        let index = p
            .active_policies_mut()
            .iter()
            .position(|&k| k == policy(previous))
            .unwrap();
        p.remove_policy(index);
    }
    p.enact_policy(policy(key));
    p.active_policies_mut().push(policy(key));
}

fn controlled_growth(until: u32) -> (Value, GameState, Vec<c6_core::CityId>) {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(pair["seat"]["leader"], "LEADER_MANSA_MUSA");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    for (n, q) in pair["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if let Some(key) = q["r"].as_str() {
            let key = key.strip_prefix("RESOURCE_").unwrap();
            let k = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }

    // The summary samples precede activation. Settlement dates are recorded.
    // Other inputs below form a controlled explanation, not a command log.
    let entities: Vec<_> = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .take(4)
        .map(|city| {
            pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["uid"] == city["uid"])
                .unwrap()
        })
        .collect();
    let mut cities = vec![];
    for turn in 2..=until {
        w.set_turn(turn);
        if turn >= 3 {
            let index = (turn - 1) as usize;
            let row = &pair["turns"][index];
            assert_eq!(row["turn"], turn);
            let pops = cities
                .iter()
                .map(|&id| w.state().cities().get(id).unwrap().population)
                .collect::<Vec<_>>();
            assert_eq!(row["population"], serde_json::json!(pops), "T{turn}");
            for (n, (&id, entity)) in cities.iter().zip(&entities).enumerate() {
                let values = economy::city_output_whole(r, w.state(), id);
                let names = ["Food", "Production", "Gold", "Science", "Culture", "Faith"];
                for (name, amount) in names.into_iter().zip(values) {
                    let sampled = match name {
                        "Production" => turn >= 59,
                        "Gold" => (n == 1 && turn >= 50) || (n > 1 && turn >= 59),
                        _ => true,
                    };
                    if sampled {
                        assert_eq!(
                            entity[name][turn.to_string()],
                            amount,
                            "T{turn} {} {name}",
                            entity["plot"]
                        );
                    }
                }
            }
            let income =
                economy::treasury::income_with_production(r, i, w.state(), actor, |_, _, _, _| {});
            for (graph, rate) in [
                ("FAITHPERTURN", income.faith),
                ("CULTURE", income.culture),
                ("SCIENCEPERTURN", income.science),
            ] {
                let sample = &pair["graphs"][graph][index];
                assert_eq!(sample[0], turn);
                assert_eq!(
                    sample[1].as_f64().unwrap() * 256.,
                    rate as f64,
                    "T{turn} {graph}"
                );
            }
            // Internal control checks. The save has no per-turn worker log.
            let capital = cities[0];
            let c = w.state().cities().get(capital).unwrap();
            assert_eq!(
                economy::city_housing(r, w.state(), capital),
                if turn >= 59 { 7 } else { 6 }
            );
            assert_eq!(
                economy::city_yields(r, w.state(), capital).food,
                600 + 100 * i32::from(c.population)
            );
            if turn <= 59 {
                assert_eq!(
                    c.food_stored,
                    match turn {
                        3..=5 => (turn - 3) * 500,
                        6..=11 => (turn - 6) * 400,
                        12..=22 => (turn - 12) * 300,
                        23..=38 => (turn - 23) * 200,
                        _ => (turn - 39) * 200,
                    } as i32
                );
            }
            if matches!(turn, 10 | 21 | 23) {
                let mut worked = c.worked_plots.clone();
                worked.sort();
                let expected = match turn {
                    10 => vec![2975, 3061],
                    21 => vec![2891, 2975, 3061],
                    _ => vec![2891, 2975, 3060, 3061],
                };
                assert_eq!(
                    worked,
                    expected.into_iter().map(PlotId::new).collect::<Vec<_>>()
                );
            }
            if turn >= 13 {
                assert_eq!(
                    economy::city_housing(r, w.state(), cities[1]),
                    if turn >= 65 { 6 } else { 5 }
                );
            }
            if turn >= 50 {
                assert_eq!(
                    w.state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .is_established(c6_rules::GovernorKind::Pingala),
                    turn >= 56
                );
            }
        }
        if turn == until {
            break;
        }
        if turn > 50 {
            w.advance_governors(actor);
        }
        // First possible hidden population payment. Three citizens work
        // nine food and consume six, so 30 stored fills the 33 food bar.
        // Supply a nearly complete order. No queue history was recorded.
        if turn == 38 {
            let capital = cities[0];
            assert_eq!(economy::food_threshold_hundredths(3), 3300);
            assert_eq!(w.state().cities().get(capital).unwrap().food_stored, 3000);
            ready_settler(&mut w, capital);
        }
        if turn == 64 {
            republic::suguba(&pair, &mut w, cities[1]);
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            let completed = economy::settle_city_activation(r, &mut w, &rt, id);
            if turn == 38 && id == cities[0] {
                assert_eq!(completed, Some(ProductionItem::Unit(i.settler)));
            }
        }
        if turn >= 58 {
            republic::orders(&pair, &mut w, turn, &cities);
        }
        if turn == 43 {
            // The v16 roster fixes the order of appointments. Leave Magnus
            // unassigned because his first posting does not survive.
            assert_eq!(pair["graphs"]["GOVERNORS"][0], serde_json::json!([43, 1.0]));
            w.player_mut(actor).unwrap().set_governor_titles(1);
            w.appoint_governor(actor, c6_rules::GovernorKind::Magnus);
            // Both policy enactments occur before the T44 sample.
            for key in ["land_surveyors", "discipline"] {
                recorded_policy(&mut w, key, None);
            }
        }
        if turn == 49 {
            // Only one governor had been hired, and his sole non-base
            // promotion in the submission is Provision.
            assert_eq!(
                pair["graphs"]["GOVERNORTITLES"][1],
                serde_json::json!([49, 1.0])
            );
            let provision = c6_rules::GovernorPromotion::Provision;
            w.player_mut(actor).unwrap().set_governor_titles(1);
            assert!(
                w.state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .can_promote_governor(provision)
            );
            w.promote_governor(actor, provision);
            iron_and_luxury(&pair, &mut w, cities[1], entities[1]);
        }
        if turn == 50 {
            // The second appointment is Pingala. His T50 posting is supplied.
            assert_eq!(pair["graphs"]["GOVERNORS"][1], serde_json::json!([50, 1.0]));
            w.player_mut(actor).unwrap().set_governor_titles(1);
            w.appoint_governor(actor, c6_rules::GovernorKind::Pingala);
            w.assign_governor(actor, c6_rules::GovernorKind::Pingala, cities[1]);
        }
        // Capital building count stays one. The second city's first
        // building coincides with a culture increase and a 240 gold
        // difference relative to the preceding turn's treasury change.
        if turn == 34 {
            let gold = &pair["graphs"]["TOTALGOLD"];
            let balance = |i: usize| gold[i - 1][1].as_f64().unwrap();
            assert_eq!(2.0 * balance(34) - balance(33) - balance(35), 240.0);
            assert_eq!(entities[0]["BuildingsConstructed"]["35"], 1);
            let second = entities[1];
            assert_eq!(second["BuildingsConstructed"]["34"], 0);
            assert_eq!(second["BuildingsConstructed"]["35"], 1);
            assert_eq!(second["BuildingsBuiltByType"]["BUILDING_MONUMENT"], 1);
            economy::create_building(r, &mut w, cities[1], i.monument);
        }
        if turn == 36 {
            // At one gross surplus food before happiness, natural growth
            // cannot fill the 33 food bar in thirteen activations.
            let before = w.state().cities().get(cities[1]).unwrap();
            assert_eq!(before.population, 3);
            let food = (before.food_stored, before.food_fraction);
            assert!(food.0 < economy::food_threshold_hundredths(3));
            assert_eq!(pair["turns"][35]["stats"]["GoodyHutsPopped"], 1);
            // Test the Survivors population reward from a nearby opening village.
            // Neither the site, entering unit nor the RNG stream was recorded.
            assert_eq!(pair["start"]["plots"][2884]["im"], "IMPROVEMENT_GOODY_HUT");
            let hut = PlotId::new(2884);
            w.place_village(hut);
            let u = crate::world::spawn_unit(r, &mut w, actor, i.warrior, hut, None);
            *w.gameplay_rng() = (0..1000)
                .map(c6_core::StockRng::from_seed)
                .find(|rng| {
                    let mut rng = *rng;
                    rng.below(5600) / 800 == 5 && rng.below(100) < 40
                })
                .unwrap();
            assert!(crate::movement::villages::enter(r, &mut w, hut, u));
            let after = w.state().cities().get(cities[1]).unwrap();
            assert_eq!(after.population, 4);
            assert_eq!((after.food_stored, after.food_fraction), food);
        }
        // Isolate the food contribution of the unimproved floodplain
        // Sugar. Its final owner is known, its acquisition date is not.
        if turn == 43 {
            let sugar = PlotId::new(3054);
            assert_eq!(pair["start"]["plots"][3054]["r"], "RESOURCE_SUGAR");
            assert_eq!(pair["end"]["plots"][3054]["oc"], pair["cities"][1]["id"]);
            crate::climate::coast::claim(r, &mut w, cities[1], sugar);
            economy::reassign_citizens(r, &mut w, cities[1]);
        }
        if matches!(turn, 2 | 12 | 45 | 66) {
            let entry = &pair["cities"][cities.len()];
            assert_eq!(entry["founded"], turn);
            let site = PlotId::new(num(&entry["plot"]));
            let settler = if turn == 45 {
                let reports = &w.state().players().get(actor).unwrap().training_reports;
                let &[(city, kind, unit)] = reports.as_slice() else {
                    panic!("expected one training report")
                };
                assert_eq!((city, kind), (cities[0], i.settler));
                // Supply the recorded destination without simulating travel.
                w.move_unit(unit, site);
                unit
            } else {
                crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None)
            };
            cities.push(crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                settler,
                site,
                String::new(),
            ));
            economy::reconcile_luxury_amenities(r, &mut w);
            if turn == 66 {
                republic::honey(&pair, &mut w, site);
            }
        }
    }
    (pair, s, cities)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_growth() {
    let (pair, mut s, cities) = controlled_growth(49);
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // Separate end-map observation, evaluated at base mine technology.
    let mine = PlotId::new(2887);
    let q = &pair["end"]["plots"][2887];
    assert_eq!(q["im"], "IMPROVEMENT_MINE");
    assert_eq!(q["oc"], pair["cities"][1]["id"]);
    assert_eq!(w.state().board().city_owner(mine), Some(cities[1]));
    w.set_improvement(mine, i.mine);
    for viewer in [None, Some(actor), Some(PlayerId::new(1))] {
        let y = economy::plot_yields(r, w.state(), mine, viewer);
        assert_eq!((y.production, y.gold), (100, 400));
    }
}

pub(super) fn ready_settler(w: &mut c6_state::WorldMut<'_>, city: c6_core::CityId) {
    order(w, city, ProductionItem::Unit(stock_rules().1.settler));
    w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
}

fn order(w: &mut c6_state::WorldMut<'_>, city: c6_core::CityId, item: ProductionItem) {
    let (r, _) = stock_rules();
    economy::can_produce(r, w.state(), city, item).unwrap();
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(city).unwrap(),
        item,
    );
    economy::queue::place_order(
        r,
        w,
        city,
        c6_state::ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    w.edit_city(city, |c| {
        c.production_overflow = 0;
        c.overflow_fraction = 0;
    });
}

fn synthetic_capital() -> (GameState, c6_core::CityId) {
    let (r, i) = stock_rules();
    let board = Board::new(10, 10, false, Terrain::Grassland);
    let mut base = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = base.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::MansaMusa));
    let site = PlotId::new(55);
    let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, settler, site, String::new());
    (base, city)
}

#[test]
fn gotm_226_settler_payment_sequence() {
    use c6_state::Delta;
    let (r, i) = stock_rules();
    let (mut base, city) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = base.world_mut(&mut log);
    let item = ProductionItem::Unit(i.settler);
    assert!(economy::can_produce(r, w.state(), city, item).is_err());
    w.edit_city(city, |c| {
        c.population = 4;
        c.food_stored = 3000;
    });
    economy::reassign_citizens(r, &mut w, city);

    for purchase in [true, false] {
        let mut s = base.clone();
        if !purchase {
            ready_settler(&mut s.world_mut(&mut log), city);
        }
        let rt = SimRuntime::rebuild(&s);
        log.clear();
        let mut w = s.world_mut(&mut log);
        if purchase {
            economy::purchase(r, &mut w, &rt, city, item);
        } else {
            assert_eq!(
                economy::credit_production(r, &mut w, &rt, city, 200),
                Some(item)
            );
        }
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            (c.population, c.food_stored, c.worked_plots.len()),
            (3, 3000, 3)
        );
        // With an empty follow-up queue, the last city edit is the
        // population payment and worker reassignment.
        let deltas = log.entries();
        let payment = deltas
            .iter()
            .rposition(|d| matches!(d, Delta::CityChanged { city: id } if *id == city))
            .unwrap();
        let creation = deltas
            .iter()
            .position(|d| matches!(d, Delta::UnitSpawned { .. }))
            .unwrap();
        assert_eq!(payment < creation, purchase, "{deltas:?}");
    }
}

mod archers;
mod borders;
mod digs;
mod dominance;
mod espionage;
mod korea;
mod republic;
mod writings;

fn iron_and_luxury(
    pair: &Value,
    w: &mut c6_state::WorldMut<'_>,
    city: c6_core::CityId,
    entity: &Value,
) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    // Only the technology count survives. Supply the prerequisites.
    for tech in [i.mining, i.bronze_working, i.pottery, i.irrigation] {
        w.player_mut(actor).unwrap().insert_tech(tech);
    }
    assert_eq!(pair["start"]["plots"][2802]["r"], "RESOURCE_IRON");
    assert_eq!(pair["end"]["plots"][3054]["im"], "IMPROVEMENT_PLANTATION");

    // Three ordinary mined hills plus center Diamonds explain the earlier
    // Gold. Supply an undated layout, then test replacing one job with Iron.
    for n in [2887, 2886, 2970, 2802] {
        assert_eq!(pair["end"]["plots"][n]["oc"], pair["cities"][1]["id"]);
        assert_eq!(pair["end"]["plots"][n]["im"], "IMPROVEMENT_MINE");
        let plot = PlotId::new(n as u32);
        if w.state().board().owner(plot).is_none() {
            crate::climate::coast::claim(r, w, city, plot);
        }
        if n == 2802 {
            let y = economy::city_output_whole(r, w.state(), city);
            assert_eq!(entity["Gold"]["49"], y[2]);
            assert_eq!(y[3], 1);
        }
        let u = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
        assert_eq!(
            economy::can_build_improvement(r, w.state(), actor, u, i.mine),
            Ok(plot)
        );
        economy::apply_build_improvement(r, i, w, u, plot, i.mine);
    }
    assert_eq!(economy::city_net_amenities(r, w.state(), city), -1);
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&PlotId::new(2802))
    );
    assert_eq!(
        &economy::city_output_whole(r, w.state(), city)[2..],
        &[13, 2, 2, 4]
    );

    // Building on worked Sugar would end the penalty but also add two
    // Gold beyond the recorded amount. Test that alternative separately.
    let mut local = w.state().clone();
    let mut log = DeltaLog::new();
    let mut branch = local.world_mut(&mut log);
    let sugar = PlotId::new(3054);
    let u = crate::world::spawn_unit(r, &mut branch, actor, i.builder, sugar, None);
    assert_eq!(
        economy::can_build_improvement(r, branch.state(), actor, u, i.plantation),
        Ok(sugar)
    );
    economy::apply_build_improvement(r, i, &mut branch, u, sugar, i.plantation);
    let planted = economy::city_output_whole(r, branch.state(), city);
    assert_eq!(planted[2], num(&entity["Gold"]["50"]) as i32 + 2);

    // Supply the same luxury off tile. Neither the trade nor its partner
    // is recorded. No payment or treasury history is inferred.
    republic::import(w, sugar);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 0);
    let imported = economy::city_output_whole(r, w.state(), city);
    assert_eq!(&planted[3..], &imported[3..]);
}
mod accepted_conversion;
mod babylon;
mod egypt;
mod levies;
mod maya;
mod norway;
mod partners;
mod shows;
mod third_party;
