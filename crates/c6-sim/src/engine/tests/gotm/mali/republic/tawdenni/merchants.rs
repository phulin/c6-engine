//! Submission timeline dates recruitment. Supply balances, movement and activations separately.
use super::*;
use crate::progression::great_people as gp;
use c6_core::UnitKind;
use c6_rules::GreatPersonClass::Merchant;
use c6_rules::great_people::individuals;

fn recruit(w: &mut WorldMut<'_>, key: &str, cost: i32) -> UnitId {
    let r = stock_rules();
    let person = individuals()
        .find(|(_, d)| d.key == key && d.class == Merchant)
        .unwrap()
        .0;
    gp::initialize(w);
    {
        let g = w.great_people_mut();
        let offer = g.current[Merchant as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = cost;
    };
    w.change_person_points(ACTOR, Merchant, cost * 100);
    let order = gp::Order::Recruit(person);
    let prepared = order.cost(r, w.state(), ACTOR).unwrap();
    order.apply(w, ACTOR, prepared);
    w.state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1
}

fn use_charge(w: &mut WorldMut<'_>, unit: UnitId, plot: PlotId) {
    let r = stock_rules();
    w.move_unit(unit, plot);
    let rt = SimRuntime::rebuild(w.state());
    gp::actions::prepare(crate::World::from_parts(r, w.state(), &rt), ACTOR, unit)
        .unwrap()
        .apply(w, ACTOR);
}

pub(super) fn activate(pair: &Value, w: &mut WorldMut<'_>, key: &str, cost: i32) {
    let r = stock_rules();
    let turn = w.state().turn();
    assert!(
        pair["graphs"]["GREATPEOPLEEARNED"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v[0] == turn)
    );
    w.player_mut(ACTOR)
        .unwrap()
        .unique_districts
        .insert(hub().index());
    let before = trade::trade_capacity(r, w.state(), ACTOR);
    let unit = recruit(w, key, cost);
    use_charge(w, unit, PlotId::new(2974));
    assert_eq!(trade::trade_capacity(r, w.state(), ACTOR), before + 1);
}

#[test]
fn gotm_226_crassus_resolves_two_equal_distance_cities_after_replacement() {
    let (mut state, _) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let found = |w: &mut WorldMut<'_>, n| {
        let site = PlotId::new(n);
        let unit = spawn_unit(w, ACTOR, UnitKind::Settler, site, None);
        crate::lifecycle::apply_found_city(w, ACTOR, unit, site, String::new())
    };
    let old = found(&mut w, 11);
    let later = found(&mut w, 15);
    w.remove_city(old).unwrap();
    let first = found(&mut w, 11);
    let plot = PlotId::new(13);
    let p = w.state().players().get(ACTOR).unwrap();
    assert_eq!(p.cities.last(), Some(&first));
    assert_eq!(p.cities_in_slot_order().nth(2), Some(later));
    let unit = recruit(&mut w, "marcus_licinius_crassus", 60);
    let gold = w.state().players().get(ACTOR).unwrap().gold;
    use_charge(&mut w, unit, plot);
    assert_eq!(w.state().board().city_owner(plot), Some(first));
    assert_eq!(w.state().players().get(ACTOR).unwrap().gold, gold + 6000);
    assert_eq!(w.state().units().get(unit).unwrap().charges, 2);
}

pub(super) fn changes(pair: &Value, w: &mut WorldMut<'_>, origin: CityId, turn: u32) {
    let r = stock_rules();
    match turn {
        89 => {
            // Temporarily reassign flat Desert before the final Industrial Zone.
            assert_eq!(pair["end"]["plots"][3056]["oc"], pair["cities"][0]["id"]);
            assert!(economy::citizens::can_swap(
                r,
                w.state(),
                ACTOR,
                origin,
                PlotId::new(3056)
            ));
            economy::borders::annex(w, origin, PlotId::new(3056));
            assert_eq!(
                trade::city_trade_route_yields(r, w.state(), origin).gold,
                2700
            );
            w.set_world_era(c6_rules::Era::Medieval);
        }
        90 => {
            assert_eq!(pair["turns"][89]["techs"], 14);
            assert_eq!(pair["turns"][90]["techs"], 15);
            w.player_mut(ACTOR)
                .unwrap()
                .techs
                .insert(c6_core::TechKind::Apprenticeship.index());
            // Remove only the T60 Dyes input, holding earlier Sugar access fixed.
            let n = w
                .state()
                .diplomacy()
                .deals()
                .iter()
                .position(|d| d.expires == 90)
                .unwrap();
            w.remove_deal(n);
            economy::reconcile_resource_changes(w);
        }
        91 => {
            // Two Markets, Foreign Trade and Zhang Qian.
            w.player_mut(ACTOR).unwrap().trade_capacity = 2;
            trade::establish_post(w, ACTOR, w.state().players().get(ACTOR).unwrap().capital);
            egypt(
                pair,
                w,
                origin,
                3577,
                &[
                    2888, 2889, 2973, 3058, 3059, 3143, 3144, 3229, 3230, 3231, 3232, 3316, 3401,
                    3402, 3403, 3487, 3488, 3489, 3490, 3575,
                ],
                true,
            );
        }
        92 => egypt(
            pair,
            w,
            origin,
            3992,
            &[
                2888, 2889, 2973, 3058, 3059, 3143, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3485,
                3570, 3654, 3739, 3823,
            ],
            false,
        ),
        93 => {
            let before = trade::city_trade_route_yields(r, w.state(), origin);
            assert_eq!(before, Yields::whole(0, 0, 52, 2, 0, 1));
            activate(pair, w, "ibn_fadlan", 155);
            assert_eq!(
                trade::city_trade_route_yields(r, w.state(), origin),
                before + Yields::whole(0, 0, 0, 0, 0, 4)
            );
            envoy(w, CityState::Zanzibar);
        }
        97 => import(w, PlotId::new(3145)),
        _ => {}
    }
}

// Only the final paths, cities and districts survive. Supply the two
// Campus completions and the earlier post on the first Egyptian route.
fn egypt(
    pair: &Value,
    w: &mut WorldMut<'_>,
    origin: CityId,
    campus: usize,
    path: &[u32],
    post: bool,
) {
    let r = stock_rules();
    let owner = PlayerId::new(3);
    w.set_met(ACTOR, owner);
    let path = path.iter().copied().map(PlotId::new).collect::<Vec<_>>();
    let center = *path.last().unwrap();
    for n in [center.index(), campus] {
        assert_eq!(pair["end"]["plots"][n]["saved_owner"], 3);
        assert_eq!(pair["end"]["plots"][n]["placed"], true);
    }
    let settler = spawn_unit(w, owner, UnitKind::Settler, center, None);
    let destination = crate::lifecycle::apply_found_city(w, owner, settler, center, String::new());
    economy::complete_item(
        w,
        destination,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Campus,
            plot: PlotId::new(campus as u32),
        },
    );
    if post {
        trade::establish_post(w, ACTOR, destination);
    }
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in &path {
            s.discovered.insert(p.index());
        }
    });
    w.remember_itinerary(origin, destination, path.clone());
    let trader = spawn_unit(w, ACTOR, UnitKind::Trader, path[0], None);
    let route = trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap();
    assert_eq!(route.path, path);
    trade::apply_establish_route(w, route);
}

// Independent Egyptian route experiment. Start with the T90 control,
// measure the pre-dispatch residual, then check every sample after dispatch.
#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_tawdenni_egyptian_routes() {
    let (pair, mut state, origin) = through_t90();
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == pair["cities"][1]["uid"])
        .unwrap();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for turn in 90..100 {
        w.set_turn(turn);
        assert_eq!(economy::settle_city_activation(&mut w, origin), None);
        trade::settle_routes(&mut w, ACTOR);
        changes(&pair, &mut w, origin, turn);
        w.set_turn(turn + 1);
        if turn == 90 {
            // The three mines change production. The Science rate is still
            // below the observed whole-yield interval before the first launch.
            let y = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(r, w.state()),
                origin,
            );
            assert_eq!(y.production_q8, 8 * 256);
            assert_eq!(history["Production"]["91"], 8);
            let minimum = i64::from(num(&history["Science"]["91"])) * 256;
            eprintln!(
                "Pre-dispatch T91 Science {} ticks, observed minimum {minimum}",
                y.income.science
            );
        } else {
            check_sample(history, w.state(), origin, turn + 1);
        }
    }
}
