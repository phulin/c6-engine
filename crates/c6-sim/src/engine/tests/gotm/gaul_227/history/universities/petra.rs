//! Recorded founding and award dates. Jobs, production orders and amenities
//! remain conditional. Keep the third city's unexplained T128 Science visible.
use super::*;
use crate::state::MomentKey;
use c6_core::UnitKind;
use progression::ages::{self, Moment};

fn moment<'a>(pair: &'a Value, t: u32, key: &str) -> &'a Value {
    pair["gaul_moments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["turn"] == t && m["kind"] == key)
        .unwrap()
}

fn finish(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

fn wonder(pair: &Value, w: &mut WorldMut<'_>, city: CityId, n: usize, t: u32, site: u32) {
    let r = stock_rules();
    let m = moment(pair, t, "MOMENT_BUILDING_CONSTRUCTED_PAST_ERA_WONDER");
    let record = &pair["cities"][n];
    assert_eq!(record["plot"], num(&m["y"]) * 84 + num(&m["x"]));
    let d = r
        .wonders
        .iter()
        .find(|d| m["extra"][0][1] == d.collection_index)
        .unwrap();
    let name = format!("BUILDING_{}", d.key.to_uppercase());
    assert!(
        record["wonders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["plot"] == site && x["type"] == name)
    );
    let plot = PlotId::new(site);
    w.transfer_territory(city, plot);
    let before = w.state().players().get(A).unwrap().ages.era_score;
    finish(w, city, ProductionItem::Wonder { kind: d.kind, plot });
    assert_eq!(
        m["score"],
        w.state().players().get(A).unwrap().ages.era_score - before
    );
}

fn mine(pair: &Value, w: &mut WorldMut<'_>, city: CityId, site: u32) {
    assert_eq!(
        pair["end"]["plots"][site as usize]["im"],
        "IMPROVEMENT_MINE"
    );
    let plot = PlotId::new(site);
    w.transfer_territory(city, plot);
    w.set_improvement(plot, c6_core::ImprovementKind::Mine);
}

fn grants_credit(w: &mut WorldMut<'_>, city: CityId) {
    let r = stock_rules();
    let jobs = w.state().cities().get(city).unwrap().worked_plots.clone();
    w.edit_city(city, |c| {
        c.food_stored = 0;
        c.food_fraction = 0;
    });
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
    // Industrialization adds one to each of the five worked Mines.
    opening.production_q8 = 31 * 256 * 110 / 100;
    opening.overflow_cap_q8 = opening.production_q8;
    economy::settle_opening(w, city, opening, crate::Activation::Live).unwrap();
    w.edit_city(city, |c| c.worked_plots = jobs);
}

pub(super) fn continue_history(
    pair: &Value,
    w: &mut WorldMut<'_>,
    cities: &[CityId],
    project: ProductionItem,
    james: UnitId,
) {
    let r = stock_rules();
    let [capital, second, third, fourth, fifth]: [CityId; 5] = cities.try_into().unwrap();
    let mut cities = cities.to_vec();
    let records = &pair["cities"];
    w.edit_age(A, |a| {
        a.era_score = num(&pair["turns"][120]["era"]);
        a.era_start_score = num(&pair["turns"][89]["era"]);
        a.era_start_shift = num(&pair["turns"][89]["cities"]) as i32 - 1;
        a.age_threshold_adjustment = 5;
    });
    for t in 121..=129u32 {
        w.set_turn(t);
        if matches!(t, 122 | 124 | 128) {
            let record = &records[cities.len()];
            assert_eq!(record["founded"], t);
            let plot = num(&record["plot"]);
            if t == 122 {
                let m = moment(pair, t, "MOMENT_CITY_BUILT_ON_TUNDRA");
                assert_eq!(num(&m["x"]) + 84 * num(&m["y"]), plot);
            }
            let city = crate::lifecycle::apply_found_city(
                w,
                A,
                UnitId::NONE,
                PlotId::new(plot),
                String::new(),
            );
            cities.push(city);
            let job = match t {
                122 => 3876,
                124 => 3460,
                _ => 3587,
            };
            if t == 128 {
                mine(pair, w, city, job);
            }
            staff(w, city, &[job]);
        }
        match t {
            121 => {
                // End the earlier conversion stretch. No intervening queue is supplied.
                w.edit_city(third, |c| {
                    c.queue.clear();
                    c.project_yields_q8 = [0; 4];
                });
                staff(w, fifth, &[3286, 3202, 3288, 3203]);
            }
            122 => {
                assert_eq!(pair["governors"][5]["turn"], t);
                w.player_mut(A).unwrap().set_governor_titles(1);
                w.appoint_governor(A, c6_rules::GovernorKind::Amani);
            }
            124 => {
                assert_eq!(records[4]["building_keys"][4], "BUILDING_WATER_MILL");
                finish(
                    w,
                    fifth,
                    ProductionItem::Building(c6_core::BuildingKind::WaterMill),
                );
            }
            125 => {
                mine(pair, w, second, 3335);
            }
            126 => {
                mine(pair, w, fifth, 3370);
                staff(w, fifth, &[3286, 3202, 3288, 3203, 3370]);
                assert_eq!(records[0]["building_keys"][8], "BUILDING_GOV_FAITH");
                let chapel = r
                    .buildings
                    .iter()
                    .find(|b| b.key == "gov_faith")
                    .unwrap()
                    .kind;
                finish(w, capital, ProductionItem::Building(chapel));
                let m = moment(pair, t, "MOMENT_GOVERNOR_ALL_APPOINTED_FIRST");
                assert_eq!(m["extra"][0][1], 0); // XP2 Defender collection index.
                assert_eq!(pair["governors"][6]["turn"], t);
                use c6_rules::GovernorKind::*;
                let p = w.state().players().get(A).unwrap();
                assert_eq!(
                    p.governors.appointments,
                    [Pingala, Liang, Moksha, Magnus, Reyna, Amani]
                );
                assert!(p.can_appoint_governor(Victor));
                w.appoint_governor(A, Victor);
                ages::record(w, A, Moment::GovernorAppointed);
                let m = moment(
                    pair,
                    t,
                    "MOMENT_PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD",
                );
                ages::record(
                    w,
                    A,
                    Moment::First(MomentKey::FirstSuzerain(PlayerId::new(num(
                        &m["extra"][0][1]
                    )))),
                );
                levy_control(pair, w);
            }
            127 => {
                mine(pair, w, third, 2838);
                staff(
                    w,
                    third,
                    &[3008, 2840, 3007, 2923, 2757, 3091, 2758, 2838, 3092],
                );
            }
            128 => {
                staff(w, cities[5], &[3876, 3793]);
                let tech = moment(pair, t, "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST");
                let industrial = r
                    .techs
                    .iter()
                    .find(|d| tech["extra"][1][1] == d.collection_index)
                    .unwrap();
                assert_eq!(industrial.key, "industrialization");
                w.player_mut(A)
                    .unwrap()
                    .techs
                    .insert(industrial.kind.index());
                let first = &pair["industry_first"];
                assert!(num(&first["turn"]) < t);
                let earlier = r
                    .techs
                    .iter()
                    .find(|d| first["extra"][1][1] == d.collection_index)
                    .unwrap();
                assert_eq!(earlier.era, industrial.era);
                w.player_mut(PlayerId::new(num(&first["seat"])))
                    .unwrap()
                    .techs
                    .insert(earlier.kind.index());
                ages::record(w, A, Moment::Technology(industrial.era));
                let ship = moment(pair, t, "MOMENT_UNIT_CREATED_FIRST_DOMAIN_SEA");
                let unit = r
                    .units
                    .iter()
                    .find(|d| ship["extra"][0][1] == d.collection_index)
                    .unwrap();
                assert_eq!(unit.key, "quadrireme");
                // Personal first. Supply an earlier rival ship and the origin.
                let first = &pair["ship_first"];
                assert!(num(&first["turn"]) < t);
                w.remember_moment(PlayerId::new(num(&first["seat"])), MomentKey::FirstShip);
                finish(w, capital, ProductionItem::Unit(unit.kind));
                assert_eq!(
                    pair["unit_counts"]["QUADRIREME"],
                    w.state()
                        .players()
                        .get(A)
                        .unwrap()
                        .unit_built_count(unit.kind)
                );
                let center = PlotId::new(3338);
                let before = economy::city_center_yields(r, w.state(), center, A);
                wonder(pair, w, second, 1, t, 3423);
                let after = economy::city_center_yields(r, w.state(), center, A);
                assert_eq!(
                    (
                        after.food - before.food,
                        after.production - before.production,
                        after.gold - before.gold
                    ),
                    (200, 100, 200)
                );
                w.edit_city(third, |c| {
                    c.production_overflow = 0;
                    c.overflow_fraction = 0;
                });
                order(w, third, project);
                grants_credit(w, third);
            }
            129 => {
                grants_credit(w, third);
                let m = moment(
                    pair,
                    t,
                    "MOMENT_PLAYER_GAVE_ENVOY_BECAME_SUZERAIN_FIRST_IN_WORLD",
                );
                ages::record(
                    w,
                    A,
                    Moment::First(MomentKey::FirstSuzerain(PlayerId::new(num(
                        &m["extra"][0][1]
                    )))),
                );
                grants::activate(w, james, pair, 1, 3338, t);
                wonder(pair, w, fourth, 3, t, 2929);
                assert_eq!(w.state().units().get(james).unwrap().charges, 3);
                mine(pair, w, third, 3092);
                staff(w, fourth, &[3179, 3012, 2926, 2927, 3014, 2843, 3177, 2845]);
                moment(pair, 130, "MOMENT_GAME_ERA_STARTED_WITH_GOLDEN_AGE");
                assert_eq!(ages::thresholds(w.state().players().get(A).unwrap()).1, 85);
                w.set_turn(130);
                assert!(ages::advance(w, Era::Renaissance).contains(&(A, Age::Golden)));
            }
            _ => {}
        }
        assert_eq!(
            pair["turns"][t as usize]["era"],
            w.state().players().get(A).unwrap().ages.era_score,
            "T{t}"
        );
        // Completion callbacks can reassign citizens. Keep these jobs
        // constant to isolate Petra's desert center and the wall grants.
        if t >= 125 {
            staff(
                w,
                second,
                &[3504, 3337, 3085, 3507, 3253, 3420, 3506, 3421, 3591, 3335],
            );
        }
        for &city in &cities {
            let target = if t == 121 && city != second { 5 } else { 3 };
            w.edit_city(city, |c| c.luxury_amenities = 0);
            let net = economy::city_net_amenities(r, w.state(), city);
            w.edit_city(city, |c| c.luxury_amenities = (target - net).max(0) as _);
        }
        sample(pair, w, &cities, t as usize + 1);
    }
}

// The single paid levy fixes total expenditure. This synthetic force is
// a pricing control only. Neither its identities nor its orders are known.
fn levy_control(pair: &Value, w: &mut WorldMut<'_>) {
    use crate::diplomacy::levy;
    let r = stock_rules();
    let m = moment(pair, 126, "MOMENT_PLAYER_LEVIED_MILITARY");
    assert_eq!(
        pair["gaul_moments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["kind"]
                .as_str()
                .unwrap()
                .starts_with("MOMENT_PLAYER_LEVIED_MILITARY"))
            .count(),
        1
    );
    let plot = num(&m["x"]) + 84 * num(&m["y"]);
    assert_eq!(
        pair["end"]["plots"][plot as usize]["saved_owner"],
        m["extra"][0][1]
    );
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    crate::lifecycle::apply_found_city(w, minor, UnitId::NONE, PlotId::new(plot), String::new());
    w.set_met(A, minor);
    w.add_envoys(A, minor, 3);
    for (unit, site) in [
        (UnitKind::Swordsman, 1674),
        (UnitKind::Swordsman, 1675),
        (UnitKind::Archer, 1676),
    ] {
        crate::world::spawn_unit(w, minor, unit, PlotId::new(site), None);
    }
    let gold = i64::from(num(&pair["turns"][125]["stats"]["Gold"]));
    w.player_mut(A).unwrap().set_gold(gold * 100);
    let cost = levy::prepare(r, w.state(), A, minor).unwrap();
    assert_eq!(cost, 24000);
    levy::apply(w, A, minor, cost);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(pair["gold_spent_levying"], p.gold_spent_levying);
    assert_eq!(p.gold, (gold - 240) * 100);
    // Keep the subsequent economy isolated from the supplied force.
    levy::return_units(w, A, minor);
    assert_eq!(w.state().players().get(A).unwrap().gold_spent_levying, 240);
}
