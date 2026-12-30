//! Controlled checks of the two Game 227 snapshots and intervening city reports.
use super::*;
use crate::WorldMut;
use crate::{SimRuntime, economy, progression::culture};
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, ImprovementKind, TechKind, UnitKind};
use c6_rules::{CityState, Era};

mod accessions;
mod actions;
mod aid;
mod bronze;
mod coast;
mod cross_tree;
mod districts;
mod excavations;
mod faith;
mod fuel;
mod governors;
mod grants;
mod hazards;
mod history;
mod imports;
mod kilwa;
mod laser_power;
mod launches;
mod lens;
mod meteors;
mod minor_research;
mod rinks;
mod survey;
mod volcanoes;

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

fn minor(w: &mut WorldMut<'_>, name: CityState) -> PlayerId {
    let r = stock_rules();
    let id = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    w.player_mut(id).unwrap().city_state = Some(name);
    w.set_met(A, id);
    id
}

// Freeze the preview rate. Supply those exact credits to the live queue
// without advancing growth or borders. A forecast factor is not a policy.
fn campus_forecast(
    s: &GameState,
    id: c6_core::CityId,
    plot: PlotId,
    base: i32,
    expected: [i32; 4],
) {
    let r = stock_rules();
    let item = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot,
    };
    let city = s.cities().get(id).unwrap();
    for ((factor, credit), turns) in [(0, base), (100, base), (50, base / 2), (150, base * 3 / 2)]
        .into_iter()
        .zip(expected)
    {
        assert_eq!(
            economy::production_turns_with_bonus(r, s, city, item, base, factor),
            Some(turns),
            "factor {factor}"
        );
        let mut trial = s.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = trial.world_mut(&mut context);
        order(&mut w, id, item);
        for t in 1..=turns {
            assert_eq!(
                economy::credit_production(&mut w, id, credit),
                (t == turns).then_some(item),
                "factor {factor}, credit {t}"
            );
        }
    }
}

#[test]
fn district_forecast_uses_the_optional_factor_once() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    w.player_mut(owner)
        .unwrap()
        .techs
        .insert(TechKind::Writing.index());
    let id = crate::lifecycle::apply_found_city(
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(44),
        String::new(),
    );
    let site = PlotId::new(46);
    w.claim_plot_for_city(id, site);
    w.edit_city(id, |c| c.production_overflow = 300);
    // 58 Production, three carried forward. The same 55 remains at all rates.
    campus_forecast(w.state(), id, site, 1000, [6, 6, 11, 4]);
    let item = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot: site,
    };
    order(&mut w, id, item);
    assert_eq!(economy::credit_production(&mut w, id, 1500), None);
    w.player_mut(owner)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    let check = |s: &GameState| {
        let city = s.cities().get(id).unwrap();
        // 18 invested, 40 remaining even after the empire price rises.
        for plot in [site, PlotId::NONE, PlotId::new(45)] {
            let query = ProductionItem::District {
                kind: DistrictKind::Campus,
                plot,
            };
            assert_eq!(
                economy::city_production_cost_hundredths(r, s, city, query),
                5800
            );
            assert_eq!(economy::production_turns(r, s, city, query, 1000), Some(4));
        }
    };
    check(w.state());
    economy::queue::place_request(
        &mut w,
        id,
        crate::state::ProductionOrder {
            item: ProductionItem::Building(BuildingKind::Monument),
            cost: 6000,
            progress: 0,
            fraction: 0,
        },
        false,
        None,
    );
    assert_eq!(
        w.state()
            .cities()
            .get(id)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        ProductionItem::Building(BuildingKind::Monument)
    );
    check(w.state());
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_opening() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    let leader = r.leader(Some(Leader::Ambiorix)).unwrap();
    crate::traits::initialize(&mut w, A, leader);
    let faith = minor(&mut w, CityState::Jerusalem);
    for site in [3344, 3590, 2670] {
        let plot = PlotId::new(site);
        assert_eq!(w.state().board().owner(plot), None);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, plot),
            c6_core::Yields::ZERO
        );
    }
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
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(num(&c["plot"])),
        String::new(),
    );
    assert_eq!(economy::city_housing(r, w.state(), id), 6);

    let founded = w.state().clone();
    // Compare automatic allocation with the effect of supplying the Jade
    // assignment evident in the yields. Neither branch issues worker orders.
    for supply_jade in [false, true] {
        let mut replay = founded.clone();
        let mut context = crate::SimRuntime::setup();
        context.collect_notices_for(c6_core::PlayerId::new(0));
        let mut w = replay.world_mut(&mut context);
        let mut others = vec![];
        let last = if supply_jade { 46 } else { 28 };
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
            if supply_jade && (turn == 20 || (25..=29).contains(&turn)) {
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
            for &(other, next) in &others {
                let sample = report(&pair, next);
                assert_eq!(
                    u32::from(w.state().cities().get(other).unwrap().population),
                    num(&sample["Population"][turn.to_string()])
                );
                let other_actual = economy::city_output_whole(r, w.state(), other);
                assert_eq!(other_actual, observed(sample), "T{turn}");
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
                // Treasury changes include one-off transactions absent
                // from the city histories. Check their net residual explicitly.
                gold: graph("TOTALGOLD", turn + 1)
                    - graph("TOTALGOLD", turn)
                    - 256
                        * match turn {
                            34 => 30,
                            36 | 38 => -25,
                            42 => 13,
                            44 => -160,
                            _ => 0,
                        },
            };
            if turn == 19 {
                assert_eq!(current.next_culture_plot, Some(PlotId::new(3344)));
                assert!(current.worked_plots.contains(&PlotId::new(3596)));
            }
            if !supply_jade && (turn == 20 || (25..=29).contains(&turn)) {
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
            // A candidate build sequence. Every order starts at zero
            // investment and keeps the actual overflow from its predecessor.
            let unit = ProductionItem::Unit;
            let gaesatae = unit(leader.unit(UnitKind::Warrior));
            let monument = ProductionItem::Building(BuildingKind::Monument);
            let start = match turn {
                5 | 33 | 36 => Some(unit(UnitKind::Builder)),
                14 => Some(unit(UnitKind::Slinger)),
                18 | 40 => Some(unit(UnitKind::Settler)),
                30 => Some(gaesatae),
                25 => Some(monument),
                _ => None,
            };
            if let Some(item) = start {
                order(&mut w, id, item);
                if turn == 40 {
                    let capital = w.state().cities().get(id).unwrap();
                    assert_eq!(capital.active_order().unwrap().cost, 14000);
                    assert_eq!(
                        w.state()
                            .players()
                            .get(A)
                            .unwrap()
                            .unit_production_rounding_q8(UnitKind::Builder),
                        -1
                    );
                }
            }
            if turn > 32 {
                w.advance_governors(A);
            }
            economy::allocate_luxuries(&mut w, A);
            let item = economy::settle_city_activation(&mut w, id);
            if turn == 19 {
                let notices = w.state().cities().get(id).unwrap().growth_notices;
                assert_eq!(
                    notices.amenities,
                    Some(num(&pair["growth"]["3427"]["notices"][3]))
                );
                assert_eq!(notices.amenities, Some(turn));
            }
            let finished = match turn {
                13 | 35 | 39 => Some(unit(UnitKind::Builder)),
                32 => Some(gaesatae),
                17 => Some(unit(UnitKind::Slinger)),
                24 | 46 => Some(unit(UnitKind::Settler)),
                29 => Some(monument),
                _ => None,
            };
            assert_eq!(item, finished, "T{turn}");
            if matches!(turn, 24 | 29 | 32 | 35 | 39 | 46) {
                let u = w.state().cities().get(id).unwrap();
                assert_eq!(
                    (u.production_overflow, u.overflow_fraction),
                    match turn {
                        24 => (770, 20),
                        29 => (570, 20),
                        32 => (455, 30),
                        39 => (557, 52),
                        _ => (0, 0),
                    },
                    "T{turn}"
                );
            }
            for &(other, record) in &others {
                if turn == num(&record["founded"]) + 1 {
                    order(&mut w, other, monument);
                }
                let item = economy::settle_city_activation(&mut w, other);
                assert_eq!(
                    item,
                    (turn == 46 && record["plot"] == 3338).then_some(monument)
                );
            }
            bronze::advance(&pair, &mut w, turn, income.faith);
            let next = &pair["cities"][1 + others.len()];
            if turn == num(&next["founded"]) {
                others.push((
                    crate::lifecycle::apply_found_city(
                        &mut w,
                        A,
                        UnitId::NONE,
                        PlotId::new(num(&next["plot"])),
                        String::new(),
                    ),
                    next,
                ));
            }
            // Supply possible intervening orders. The first Mine reaches Jade
            // without a purchase, and the third connects that luxury.
            match turn {
                9 => {
                    w.add_envoys(A, faith, 1);
                }
                14 | 19 | 20 | 39..=43 => {
                    let (site, improvement, owner) = match turn {
                        14 => (3511, ImprovementKind::Mine, id),
                        19 => (3512, ImprovementKind::Mine, id),
                        20 => (3596, ImprovementKind::Mine, id),
                        39 => {
                            assert_eq!(
                                pair["graphs"]["GOVERNORTITLES"][1],
                                serde_json::json!([39, 1.0])
                            );
                            assert_eq!(w.state().players().get(A).unwrap().governor_titles, 1);
                            w.promote_governor(A, c6_rules::GovernorPromotion::Researcher);
                            (3337, ImprovementKind::Farm, others[0].0)
                        }
                        40 => (3342, ImprovementKind::Plantation, id),
                        41 => (3422, ImprovementKind::Mine, others[0].0),
                        42 => (3426, ImprovementKind::Plantation, id),
                        _ => (3506, ImprovementKind::Mine, others[0].0),
                    };
                    let site = PlotId::new(site);
                    assert_eq!(w.state().board().city_owner(site), Some(owner));
                    let builder =
                        crate::world::spawn_unit(&mut w, A, UnitKind::Builder, site, None);
                    economy::apply_build_improvement(&mut w, builder, site, improvement);
                    if turn == 41 {
                        for plot in [3421, 3506] {
                            assert_eq!(
                                w.state().board().city_owner(PlotId::new(plot)),
                                Some(owner)
                            );
                        }
                    }
                }
                32 => {
                    assert_eq!(pair["graphs"]["GOVERNORS"][0], serde_json::json!([32, 1.0]));

                    assert_eq!(w.state().players().get(A).unwrap().governor_titles, 1);
                    w.appoint_governor(A, c6_rules::GovernorKind::Pingala);
                    w.assign_governor(A, c6_rules::GovernorKind::Pingala, id);
                }
                18 => {
                    assert_eq!(pair["turns"][17]["stats"]["GoodyHutsPopped"], 1);
                    crate::progression::religion::benefits::change(&mut w, id, |c| {
                        c.population += 1
                    });
                }
                _ => {}
            }
        }
        let warnings = context
            .notices()
            .iter()
            .filter(|e| {
                matches!(e, crate::Notice::CityGrowth(row)
                if row.city == id && row.warning == crate::state::reports::GrowthWarning::Amenities)
            })
            .count();
        assert_eq!(warnings, 1);
        let w = replay.world_mut(&mut context);
        let current = w.state().cities().get(id).unwrap();
        assert_eq!(current.population, 5);
        if supply_jade {
            assert_eq!(city["BuildingsConstructed"]["29"], 1);
            assert_eq!(city["BuildingsConstructed"]["30"], 2);
            let second = report(&pair, others[0].1);
            assert_eq!(second["BuildingsConstructed"]["46"], 0);
            assert_eq!(second["BuildingsConstructed"]["47"], 1);
            assert_eq!(
                second["Culture"]["47"],
                economy::city_output_whole(r, w.state(), others[0].0)[4]
            );
            assert!(
                c["districts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["type"] == "DISTRICT_CAMPUS" && d["plot"] == 3344)
            );
            for &(_, record) in &others {
                let sample = report(&pair, record);
                assert_eq!(sample["DistrictsConstructed"]["47"], 2);
            }
            assert_eq!(city["DistrictsConstructed"]["47"], 2);
            let item = ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: PlotId::new(3344),
            };
            let capital = w.state().cities().get(id).unwrap();
            assert_eq!(
                economy::city_production_cost_hundredths(r, w.state(), capital, item),
                9700
            );
            assert_eq!(
                economy::forecast_turns(r, w.state(), capital, item, 0),
                Some(8)
            );
            assert_eq!(
                economy::forecast_turns(r, w.state(), capital, item, 150),
                Some(5)
            );
            campus_forecast(w.state(), id, PlotId::new(3344), 1300, [8, 8, 15, 5]);
            districts::campuses(&pair, w.state(), [id, others[0].0, others[1].0]);
            history::run(&pair, w.state(), [id, others[0].0, others[1].0]);
        }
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
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 4335)
        .unwrap();
    let id = crate::lifecycle::apply_found_city(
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
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let cardiff = minor(&mut w, CityState::Cardiff);
    w.add_envoys(A, cardiff, 3);
    assert_eq!(
        pair["totals"]["CurrentGovernment"]["GOVERNMENT_SYNTHETIC_TECHNOCRACY"],
        0
    );
    let player = w.player_mut(A).unwrap();
    player.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    player.era = Era::Future;
    player.techs.insert(TechKind::Flight.index());
    player.techs.insert(
        r.techs
            .iter()
            .find(|g| g.key == "computers")
            .unwrap()
            .kind
            .index(),
    );
    for key in ["environmentalism", "conservation"] {
        player
            .civics
            .insert(r.civics.iter().find(|g| g.key == key).unwrap().kind.index());
    }
    let mut cities = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let id = crate::lifecycle::apply_found_city(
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
            let site = PlotId::new(num(&c["live_buildings"][name.as_str().unwrap()]));
            w.edit_city(id, |city| city.building_plots.push((d.kind, site)));
        }
    }
    districts::theaters(&pair, w.state(), &cities);
    excavations::displays(&pair, &mut w, &cities);
    lens::check(&pair, &mut w, &cities);
    assert_eq!(cities.len(), 15);
    let mut diffs = vec![];
    for (id, c) in cities {
        let observed = num(&report(&pair, c)["Tourism"]["221"]) as i32;
        let actual = culture::city_tourism_per_turn(r, w.state(), id).unwrap();
        if actual != observed {
            diffs.push((num(&c["plot"]), actual, observed));
        }
    }
    assert!(diffs.is_empty(), "{diffs:?}");
}
