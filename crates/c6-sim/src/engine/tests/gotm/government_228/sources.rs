use super::*;
use c6_core::{BeliefId, ReligionId};
use c6_core::{DistrictKind, ResourceKind};

pub(super) fn followers(d: &Value, w: &mut crate::WorldMut<'_>) {
    use c6_rules::ReligionKind::*;
    let r = stock_rules();
    let belief = |name: &str| r.beliefs.iter().find(|v| v.key == name).unwrap().id;
    // The T33, 34, 45 and 79 founding moments identify the founders.
    // Only the local majority's two saved beliefs are needed here.
    let religions = [
        (2, Confucianism),
        (3, Protestantism),
        (4, Orthodoxy),
        (5, Judaism),
    ]
    .map(|(seat, kind)| {
        w.register_religion_with_identity(
            crate::state::Religion {
                id: ReligionId::NONE,
                founder: PlayerId::new(seat),
                holy_city: c6_core::CityId::NONE,
                founder_belief: BeliefId::NONE,
                follower_belief: if kind == Confucianism {
                    belief("feed_the_world")
                } else {
                    BeliefId::NONE
                },
                worship: (kind == Confucianism).then(|| belief("synagogue")),
                enhancer: None,
            },
            kind.identity(None).unwrap(),
        )
    });
    for row in d["cities"].as_array().unwrap() {
        let city = w
            .state()
            .city_at_plot(PlotId::new(num(&row["plot"])))
            .unwrap()
            .0;
        let rows = row["pressure"].as_array().unwrap();
        let religion = |v: &Value| {
            v[0].as_u64()
                .map_or(ReligionId::NONE, |n| religions[n as usize])
        };
        w.edit_city(city, |c| {
            c.faiths.clear();
            for e in rows {
                c.add_pressure_q8(religion(e), num(&e[2]) as i32);
            }
            assert_eq!(c.majority_religion(), Some(religions[0]));
            for e in rows {
                assert_eq!(u32::from(c.followers(religion(e))), num(&e[1]));
            }
        });
    }
}

pub(super) fn production(d: &Value, w: &mut crate::WorldMut<'_>) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let city = |q| w.state().city_at_plot(PlotId::new(q)).unwrap().0;
    let suguba = r.districts.iter().find(|v| v.key == "suguba").unwrap().kind;
    let targets = [
        (city(2395), DistrictKind::CommercialHub, 2397),
        (city(1247), DistrictKind::CommercialHub, 1078),
        (city(1736), DistrictKind::CommercialHub, 1737),
        (city(2220), suguba, 2137),
        (city(2395), DistrictKind::Encampment, 2480),
        (city(2395), DistrictKind::IndustrialZone, 2312),
        (city(2220), DistrictKind::IndustrialZone, 2305),
    ];
    let aerodrome = city(2916);
    for (id, kind, plot) in targets {
        let center = w.state().cities().get(id).unwrap().districts[0];
        let mut district = *w.state().districts().get(center).unwrap();
        district.kind = kind;
        district.plot = PlotId::new(plot);
        w.insert_district(district);
    }
    w.player_mut(PlayerId::new(6))
        .unwrap()
        .active_policies_mut()
        .push(
            r.policies
                .iter()
                .find(|p| p.key == "wisselbanken")
                .unwrap()
                .kind,
        );
    // Supply two Coal for eight Power and one Oil for the queued Biplane.
    w.player_mut(actor).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    w.player_mut(actor).unwrap().strategic_stock[ResourceKind::Oil.index()] = 1;
    crate::economy::power::refresh_demand(w, actor);
    let deliveries = economy::power::dispatch(w, actor, None);
    assert_eq!(deliveries.len(), 3);
    for row in d["cities"].as_array().unwrap() {
        let c = w
            .state()
            .city_at_plot(PlotId::new(num(&row["plot"])))
            .unwrap()
            .1;
        assert_eq!(
            u64::from(c.power_supplied),
            row["power"]["delivered"].as_u64().unwrap_or(0)
        );
    }
    // The fuel debit triggers an allocation while both regional venues
    // are still unpowered. Their final deliveries are zero as well.
    treasury::check_amenities(d, w.state());
    let plane = r.units.iter().find(|u| u.key == "biplane").unwrap().kind;
    order(w, aerodrome, ProductionItem::Unit(plane));
}

pub(super) fn points(d: &Value, w: &mut crate::WorldMut<'_>) {
    use crate::progression::great_people as gp;
    use c6_rules::GreatPersonClass::*;
    let r = stock_rules();
    let actor = PlayerId::new(0);
    // DoTurnActivate awards points before city production. Withhold the
    // Bank and Stock Exchange for the two T203 building count increases.
    let stock = r
        .buildings
        .iter()
        .find(|v| v.key == "stock_exchange")
        .unwrap()
        .kind;
    let completed = [(2905, c6_core::BuildingKind::Bank), (3329, stock)].map(|(q, k)| {
        let e = d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == q)
            .unwrap();
        assert_eq!(
            num(&e["BuildingsConstructed"]["203"]),
            1 + num(&e["BuildingsConstructed"]["202"])
        );
        (w.state().city_at_plot(PlotId::new(q)).unwrap().0, k)
    });
    for (c, b) in completed {
        w.remove_city_building(c, b);
    }
    closing_accounts(d, w.state(), completed);
    gp::initialize(w);
    w.great_people_mut().current[Prophet as usize] = None;
    gp::settle_great_people(w, actor);
    let p = w.state().players().get(actor).unwrap();
    for class in [
        General, Admiral, Engineer, Merchant, Prophet, Scientist, Writer, Artist, Musician,
    ] {
        let name = format!("{class:?}").to_ascii_lowercase();
        assert_eq!(
            p.gp_earned[class as usize] * 256 / 100,
            d["earned_q8"][name]
        );
    }
    assert_eq!(
        gp::unused_faith_q8(r, w.state(), p),
        d["earned_q8"]["prophet"]
    );
    for (c, b) in completed {
        economy::create_building(w, c, b);
    }
}

/// Supply the implied opening balances, isolating the T203 credit/debit
/// sequence from earlier project completions and patronage decisions.
fn closing_accounts(
    d: &Value,
    s: &GameState,
    completed: [(c6_core::CityId, c6_core::BuildingKind); 2],
) {
    use crate::progression::great_people as gp;
    use crate::state::great_people::Offer;
    use c6_rules::{GreatPersonClass as Class, great_people::individuals};
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_world_era(Era::Industrial);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    let offer = |row: &Value| Offer {
        person: individuals()
            .find(|(_, def)| row["person"] == def.key)
            .unwrap()
            .0,
        cost: num(&row["cost"]) as i32,
        claimant: None,
        passed: Default::default(),
    };
    let ada = offer(d["recruitment"].as_array().unwrap().last().unwrap());
    assert_eq!(ada.person.definition().unwrap().key, "ada_lovelace");
    let mut current = [None; Class::COUNT];
    for class in Class::TIMELINE {
        let name = format!("{class:?}").to_ascii_lowercase();
        if class != Class::Prophet {
            current[class as usize] = Some(offer(&d["offers"][name]));
        }
    }
    {
        let gp = w.great_people_mut();
        gp.initialized = true;
        gp.current = current;
        gp.current[Class::Engineer as usize] = Some(ada);
    };
    for (class, start) in Class::TIMELINE
        .into_iter()
        .zip([90, 311, 413, 728, 454, 639, 12, 118, 296])
    {
        w.change_person_points(actor, class, start * 100);
    }
    gp::settle_great_people(&mut w, actor);
    let claimed = w.state().great_people().offer(Class::Engineer).unwrap();
    assert_eq!(claimed.claimant, Some(actor));
    for (city, building) in completed {
        economy::create_building(&mut w, city, building);
    }
    let order = gp::Order::Recruit(ada.person);
    let prepared = order.cost(r, w.state(), actor).unwrap();
    order.apply(&mut w, actor, prepared);
    let past = w.state().great_people().past.last().unwrap();
    let unit = w.state().units().get(past.recipient.unwrap().1).unwrap();
    assert_eq!(unit.plot.index(), d["ada"]["plot"]);
    assert_eq!(unit.charges, d["ada"]["charges"]);
    assert_eq!(unit.movement.q8(), d["ada"]["moves"]);
    // The replacement draw depends on the global history and RNG.
    w.great_people_mut().current = current;
    let accounts: Vec<_> = gp::point_accounts(r, w.state(), actor).collect();
    assert_eq!(accounts.len(), 9);
    for a in accounts {
        let name = format!("{:?}", a.class).to_ascii_lowercase();
        assert_eq!(a.total_q8, d["balance_q8"][&name], "{name}");
        assert_eq!(a.earned_q8, d["earned_q8"][&name], "{name}");
        let additions = if a.class == Class::Merchant { 512 } else { 0 };
        assert_eq!(i64::from(a.recurring_q8), a.earned_q8 + additions, "{name}");
    }
    let offers: Vec<_> = Class::TIMELINE
        .into_iter()
        .filter_map(|class| gp::quote(r, w.state(), actor, class))
        .collect();
    assert_eq!(offers.len(), 8);
    assert!(offers.iter().all(|o| !o.can_recruit && !o.claimed_by_you));
    let next = offers
        .iter()
        .find(|o| o.person.definition().unwrap().key == "shah_jahan")
        .unwrap();
    assert_eq!((next.gold_cost, next.faith_cost), (Some(12980), Some(8670)));
}

pub(super) fn trade(d: &Value, w: &mut crate::WorldMut<'_>) {
    use c6_rules::{Age, Dedication, great_people::actions::Legacy};
    let r = stock_rules();
    let actor = PlayerId::new(0);
    for q in d["rail"].as_array().unwrap() {
        w.set_route(PlotId::new(num(q)), c6_core::RouteTier::Railroad);
    }
    for q in d["posts"].as_array().unwrap() {
        let city = w.state().city_at_plot(PlotId::new(num(q))).unwrap().0;
        w.edit_city(city, |c| {
            c.trading_posts.insert(actor.index());
        });
    }
    for q in [2741, 3750] {
        let city = w.state().city_at_plot(PlotId::new(q)).unwrap().0;
        w.edit_city(city, |c| c.incoming_trade_bonuses = 1);
    }
    for (seat, techs) in d["trade_techs"].as_object().unwrap() {
        let p = w.player_mut(PlayerId::new(seat.parse().unwrap())).unwrap();
        for key in techs.as_array().unwrap() {
            p.techs
                .insert(r.techs.iter().find(|v| key == &v.key).unwrap().kind.index());
        }
    }
    for (center, deposits) in d["trade_resources"].as_object().unwrap() {
        let (city, _) = w
            .state()
            .city_at_plot(PlotId::new(center.parse().unwrap()))
            .unwrap();
        for q in deposits.as_array().unwrap() {
            let plot = PlotId::new(num(q));
            let key =
                d["end"]["plots"][plot.index()]["r"].as_str().unwrap()[9..].to_ascii_lowercase();
            let Some(res) = r.resources.iter().find(|v| v.key == key) else {
                continue;
            };
            if !matches!(
                res.class,
                c6_rules::ResourceClass::Luxury | c6_rules::ResourceClass::Strategic
            ) {
                continue;
            }
            w.transfer_territory(city, plot);
            w.set_resource(plot, res.kind);
        }
    }
    for (j, value) in d["major_culture"][0]["dominant"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if value == 1 {
            w.player_mut(actor).unwrap().tourism.dominant_over.insert(j);
        }
    }
    w.retire_person(actor, Legacy::StrategicTradeGold);
    let from = w.state().city_at_plot(PlotId::new(2912)).unwrap().0;
    let to = w.state().city_at_plot(PlotId::new(2395)).unwrap().0;
    // Counterfactual only. Survey the recorded itinerary before granting
    // the active dedication, then lose sight of the partner city.
    let path = w.state().trade_itinerary(from, to).unwrap().to_vec();
    for plot in path {
        let memory = crate::visibility::snapshot_plot_for_player(r, w.state(), actor, plot);
        w.update_player_sight(actor, |p, _, _| {
            p.visible.insert(plot.index());
            p.discovered.insert(plot.index());
            p.remembered[plot.index()] = memory;
        });
    }
    let market = economy::trade::ForeignMarket::observe(r, w.state(), from, to).unwrap();
    let ordinary = crate::economy::trade::Search::new(r, w.state(), actor)
        .bid(from, to, Some(&market))
        .unwrap();
    w.update_player_sight(actor, |p, _, _| {
        p.visible.remove(2395);
    });
    w.edit_age(actor, |a| {
        a.age = Age::Golden;
        a.dedications.insert(Dedication::ReformTheCoinage as usize);
    });
    let golden = economy::trade::route_yields(r, w.state(), from, to);
    let remembered = crate::economy::trade::Search::new(r, w.state(), actor)
        .bid(from, to, Some(&market))
        .unwrap();
    assert_eq!(remembered.dispatched_q8.hundredths(), golden);
    assert_eq!(
        remembered.forecast_q8.gold - ordinary.forecast_q8.gold,
        5 * 3 * 256
    );
    assert_eq!(
        remembered.dispatched_q8.gold - ordinary.dispatched_q8.gold,
        5 * 3 * 256
    );
}
