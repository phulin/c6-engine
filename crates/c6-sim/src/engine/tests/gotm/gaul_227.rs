//! Controlled checks of the two Game 227 snapshots and intervening city reports.
use super::*;
use crate::{SimRuntime, economy, progression::culture};
use c6_rules::{CityState, Era};
use c6_state::WorldMut;

const A: PlayerId = PlayerId::new(0);

fn pair() -> Value {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_AMBIORIX");
    assert_eq!(pair["end"]["turn"], 221);
    pair
}

fn report<'a>(pair: &'a Value, c: &Value) -> &'a Value {
    pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == c["uid"])
        .unwrap()
}

fn minor(w: &mut WorldMut<'_>, name: CityState) -> PlayerId {
    let (r, i) = stock_rules();
    let id = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(id).unwrap().set_city_state(Some(name));
    w.set_met(A, id);
    id
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_opening() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let faith = minor(&mut w, CityState::Jerusalem);
    let c = &pair["cities"][0];
    let city = report(&pair, c);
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
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }
    w.set_turn(num(&c["founded"]));
    let id = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(num(&c["plot"])),
        String::new(),
    );
    assert_eq!(economy::city_housing(r, w.state(), id), 6);
    let next = &pair["cities"][1];
    let founded = w.state().clone();
    // Compare automatic allocation with the effect of supplying the Jade
    // assignment evident in the yields. Neither branch issues worker orders.
    for supply_jade in [false, true] {
        let mut replay = founded.clone();
        let mut w = replay.world_mut(&mut log);
        let mut second = None;
        let last = if supply_jade { 29 } else { 28 };
        for turn in 5..=last {
            w.set_turn(turn);
            let observed = |city: &Value| {
                ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
                    .map(|k| num(&city[k][turn.to_string()]) as i32)
            };
            let substitute = |w: &mut WorldMut<'_>| {
                let from = PlotId::new(if turn == 20 { 3344 } else { 3511 });
                let jade = PlotId::new(3596);
                let current = w.state().cities().get(id).unwrap();
                assert!(current.worked_plots.contains(&PlotId::new(3512)));
                assert!(current.worked_plots.contains(&from), "T{turn}");
                assert!(!current.worked_plots.contains(&jade));
                w.edit_city(id, |c| {
                    *c.worked_plots.iter_mut().find(|p| **p == from).unwrap() = jade;
                });
            };
            if supply_jade && (turn == 20 || turn >= 25) {
                substitute(&mut w);
            }
            let current = w.state().cities().get(id).unwrap();
            assert_eq!(
                u32::from(current.population),
                num(&city["Population"][turn.to_string()]),
                "T{turn}"
            );
            let actual = economy::city_output_whole(r, w.state(), id);
            let mut batch = crate::modifiers::YieldBatch::new(r, w.state());
            let mut income = economy::opening_yields(&mut batch, id).income;
            if let Some(other) = second {
                let sample = report(&pair, next);
                assert_eq!(
                    u32::from(w.state().cities().get(other).unwrap().population),
                    num(&sample["Population"][turn.to_string()])
                );
                assert_eq!(
                    economy::city_output_whole(r, w.state(), other),
                    observed(sample),
                    "T{turn}"
                );
                income += economy::opening_yields(&mut batch, other).income;
            }
            let graph = |key: &str, t: u32| {
                let entry = &pair["graphs"][key][t as usize - 1];
                assert_eq!(entry[0], t);
                (entry[1].as_f64().unwrap() * 256.0) as i64
            };
            let expected = economy::IncomeQ8 {
                science: graph("SCIENCEPERTURN", turn),
                culture: graph("CULTURE", turn),
                faith: graph("FAITHPERTURN", turn),
                gold: graph("TOTALGOLD", turn + 1) - graph("TOTALGOLD", turn),
            };
            if turn == 19 {
                assert_eq!(current.next_culture_plot, Some(PlotId::new(3344)));
                assert!(current.worked_plots.contains(&PlotId::new(3596)));
            }
            if !supply_jade && (turn == 20 || turn >= 25) {
                assert_eq!(actual[0], observed(city)[0] + 1);
                if turn == 20 {
                    assert_eq!(actual, [16, 10, 9, 4, 4, 1]);
                    assert_eq!(income.culture, 1037);
                    assert_eq!(income.gold, 2304);
                } else {
                    assert_eq!(actual[4], observed(city)[4] - 1);
                    assert_eq!(income.culture, expected.culture - 256);
                    assert_eq!(income.gold, expected.gold);
                }
                assert_eq!(income.science, expected.science);
                assert_eq!(income.faith, expected.faith);
            } else {
                assert_eq!(actual, observed(city), "T{turn}");
                assert_eq!(income, expected, "T{turn}");
            }
            if turn == 24 {
                super::mali::ready_settler(&mut w, id);
            }
            economy::allocate_luxuries(r, &mut w, A);
            let rt = SimRuntime::rebuild(w.state());
            let item = economy::settle_city_activation(r, &mut w, &rt, id);
            if turn == 24 {
                assert_eq!(item, Some(ProductionItem::Unit(i.settler)));
            }
            if let Some(other) = second {
                economy::settle_city_activation(r, &mut w, &rt, other);
            }
            if turn == num(&next["founded"]) {
                second = Some(crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    A,
                    UnitId::NONE,
                    PlotId::new(num(&next["plot"])),
                    String::new(),
                ));
            }
            // Supply possible intervening orders. The first Mine reaches Jade
            // without a purchase, and the third connects that luxury.
            match turn {
                9 => {
                    w.add_envoys(A, faith, 1);
                }
                14 | 19 | 20 => {
                    w.player_mut(A).unwrap().insert_tech(i.mining);
                    let site = PlotId::new(match turn {
                        14 => 3511,
                        19 => 3512,
                        _ => 3596,
                    });
                    assert_eq!(w.state().board().city_owner(site), Some(id));
                    let builder = crate::world::spawn_unit(r, &mut w, A, i.builder, site, None);
                    economy::apply_build_improvement(r, i, &mut w, builder, site, i.mine);
                    economy::reconcile_resource_changes(r, &mut w);
                }
                16 => w
                    .player_mut(A)
                    .unwrap()
                    .active_policies_mut()
                    .push(i.god_king),
                26 => {
                    let mut player = w.player_mut(A).unwrap();
                    let policies = player.active_policies_mut();
                    policies.clear();
                    policies.push(i.urban_planning);
                }
                18 => {
                    assert_eq!(pair["turns"][17]["stats"]["GoodyHutsPopped"], 1);
                    crate::progression::religion::benefits::change(r, &mut w, id, |c| {
                        c.population += 1
                    });
                }
                _ => {}
            }
        }
        let current = w.state().cities().get(id).unwrap();
        assert_eq!(current.population, 5);
        assert_eq!(num(&city["Population"][last.to_string()]), 4);
        assert_eq!(
            num(&city["Population"][(last + 1).to_string()]),
            if supply_jade { 5 } else { 4 }
        );
    }
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_impassable_border_yields() {
    use c6_core::Yields;
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let city = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 4335)
        .unwrap();
    let id = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(4335),
        String::new(),
    );
    let output = |s: &GameState, p| economy::plot_yields(r, s, PlotId::new(p), Some(A));
    assert_eq!(pair["start"]["plots"][69]["f"], "FEATURE_ICE");
    assert_eq!(output(w.state(), 69), Yields::ZERO);
    for p in [4504, 4505] {
        assert_eq!(pair["end"]["plots"][p]["oc"], city["id"]);
        assert_eq!(pair["start"]["plots"][p]["f"], "FEATURE_EYJAFJALLAJOKULL");
        assert_eq!(output(w.state(), p as u32), Yields::ZERO);
        w.transfer_territory(id, PlotId::new(p as u32));
        assert_eq!(output(w.state(), p as u32), Yields::ZERO);
    }
    assert_eq!(output(w.state(), 4421), Yields::whole(2, 1, 0, 0, 2, 0));
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_final_tourism() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let cardiff = minor(&mut w, CityState::Cardiff);
    w.add_envoys(A, cardiff, 3);
    assert_eq!(
        pair["totals"]["CurrentGovernment"]["GOVERNMENT_SYNTHETIC_TECHNOCRACY"],
        0
    );
    let mut player = w.player_mut(A).unwrap();
    player.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    player.set_era(Era::Future);
    player.insert_tech(i.flight);
    player.insert_tech(r.techs.iter().find(|g| g.key == "computers").unwrap().kind);
    for key in ["environmentalism", "conservation"] {
        player.insert_civic(r.civics.iter().find(|g| g.key == key).unwrap().kind);
    }
    let mut cities = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
        w.edit_city(id, |city| city.population = num(&c["pop"]) as u16);
        cities.push((id, c));
    }
    for (n, q) in pair["end"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, q)| q["o"] == 0)
    {
        let site = PlotId::new(n as u32);
        let id = cities.iter().find(|(_, c)| q["oc"] == c["id"]).unwrap().0;
        w.transfer_territory(id, site);
        if let Some(name) = q["im"].as_str() {
            let key = name.trim_start_matches("IMPROVEMENT_");
            let imp = r
                .improvements
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_improvement(site, imp.kind);
            if q["p"] == true {
                w.set_improvement_pillaged(site, true);
            }
        }
    }
    for &(id, c) in &cities {
        for wonder in c["wonders"].as_array().unwrap() {
            let key = wonder["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_");
            let d = r
                .wonders
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.complete_wonder(d.kind, id, PlotId::new(num(&wonder["plot"])));
        }
        for name in c["buildings"].as_array().unwrap() {
            let key = match name.as_str().unwrap().trim_start_matches("BUILDING_") {
                "WALLS" => "ancient_walls",
                "CASTLE" => "medieval_walls",
                k @ ("ARENA" | "STADIUM" | "AQUATICS_CENTER" | "FERRIS_WHEEL" | "LIGHTHOUSE"
                | "SEAPORT" | "SHIPYARD") => k,
                _ => continue,
            };
            let d = r
                .buildings
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.add_city_building(id, d.kind);
        }
    }
    let mut diffs = vec![];
    for (id, c) in cities {
        if c["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["type"] == "DISTRICT_THEATER")
        {
            continue;
        }
        let observed = num(&report(&pair, c)["Tourism"]["221"]) as i32;
        let actual = culture::city_tourism_per_turn(r, w.state(), id).unwrap();
        if actual != observed {
            diffs.push((num(&c["plot"]), actual, observed));
        }
    }
    assert!(diffs.is_empty(), "{diffs:?}");
}
