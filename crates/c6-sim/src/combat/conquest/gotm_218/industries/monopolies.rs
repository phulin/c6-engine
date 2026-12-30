use super::*;
use crate::WorldMut;
use crate::state::MomentKey;
use economy::luxuries::monopolies::{bonus, record};

fn player(w: &mut WorldMut<'_>, kind: PlayerKind) -> PlayerId {
    let (r, ids) = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        kind,
        84 * 54,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ))
}
fn rates(r: &CompiledRules, s: &GameState, id: PlayerId) -> (i32, i32) {
    let b = bonus(r, s, s.players().get(id).unwrap());
    (b.gold, b.tourism_percent)
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_final_monopolies() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = enabled();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let entities = d["city_entities"].as_array().unwrap();
    for i in 1..8 {
        assert!(
            entities
                .iter()
                .any(|e| e["owner"] == i && e["Population"]["147"].as_i64().is_some_and(|n| n > 0))
        );
        if i > 1 {
            player(&mut w, PlayerKind::Major);
        }
    }
    let plots = d["end"]["plots"].as_array().unwrap();
    assert!(!plots.iter().any(|x| x["im"] == "IMPROVEMENT_CORPORATION"));
    // Project all luxury types with local holdings. The only foreign
    // cotton is unowned, and nobody else can extract the other three.
    let mut sites = Vec::new();
    for key in [
        "cotton", "cocoa", "tobacco", "silver", "jade", "mercury", "diamonds", "coffee", "sugar",
        "citrus",
    ] {
        let k = resource(&r, key);
        let name = format!("RESOURCE_{}", key.to_uppercase());
        for (i, row) in plots.iter().enumerate().filter(|(_, x)| x["r"] == name) {
            assert_eq!(d["start"]["plots"][i]["r"], name);
            let plot = PlotId::from_index(i);
            w.set_resource(plot, k);
            if row["o"] != 0 {
                if key == "cotton" {
                    assert!(row["saved_owner"].is_null());
                }
                continue;
            }
            let city = d["cities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == row["oc"])
                .unwrap();
            let center = PlotId::new(city["plot"].as_u64().unwrap() as u32);
            sites.push((plot, center, row));
        }
    }
    assert_eq!(sites.len(), 17);
    for &(plot, center, row) in &sites {
        if w.state().board().city_owner(center).is_none() {
            lifecycle::apply_found_city(
                &r,
                ids,
                &mut w,
                owner,
                UnitId::NONE,
                center,
                String::new(),
            );
        }
        let city = w.state().board().city_owner(center).unwrap();
        assert_eq!(w.state().cities().get(city).unwrap().plot, center);
        if w.state().board().city_owner(plot) != Some(city) {
            w.transfer_territory(city, plot);
        }
        assert_eq!(row["p"], false);
        let kind = match row["im"].as_str() {
            Some("IMPROVEMENT_PLANTATION") => ids.plantation,
            Some("IMPROVEMENT_MINE") => ids.mine,
            Some("IMPROVEMENT_INDUSTRY") => r.industry.as_ref().unwrap().kind,
            _ => {
                assert_eq!(plot, center);
                continue;
            }
        };
        w.set_improvement(plot, kind);
    }
    assert_eq!(rates(&r, w.state(), owner), (80, 231));
    super::corporations::follow_on(&r, ids, w.state().clone());
    crate::progression::culture::gotm_218::submission(&r, w.state().clone(), &d);
    let budget = |s: &GameState| {
        let mut cities = 0;
        let empire = economy::treasury::budget(&r, ids, s, owner, |_, opening| {
            cities += opening.income.gold
        });
        empire.total.gold - cities
    };
    let before = budget(w.state());
    // In a controlled pillage, the unowned deposit stays in the denominator.
    // Subtract city income to isolate the monopoly from the worked plantation.
    w.damage_improvement_with_rules(&r, PlotId::new(956));
    assert_eq!(rates(&r, w.state(), owner), (75, 189));
    assert_eq!(before - budget(w.state()), 5 * 256);
    w.damage_improvement_with_rules(&r, PlotId::new(3908));
    assert_eq!(rates(&r, w.state(), owner), (55, 168));
}

#[test]
fn gotm_218_monopoly_control_and_moments() {
    let (r, ids) = enabled();
    let (plain, _) = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let m = player(&mut w, PlayerKind::CityState);
    let found = |w: &mut WorldMut<'_>, owner, i| {
        lifecycle::apply_found_city(
            &r,
            ids,
            w,
            owner,
            UnitId::NONE,
            PlotId::new(i),
            String::new(),
        )
    };
    let home = found(&mut w, a, 2057);
    let abroad = found(&mut w, b, 2482);
    found(&mut w, m, 3733);
    let k = resource(&r, "cocoa");
    let [own, other, minor, extra] = [1972, 2483, 3734, 3732].map(PlotId::new);
    for site in [own, other, minor, extra] {
        w.set_resource(site, k);
    }
    w.add_envoys(a, m, 3);
    assert_eq!(rates(&r, w.state(), a), (0, 0));
    w.set_improvement(own, ids.plantation);
    assert_eq!(rates(&r, w.state(), a), (10, 3));
    assert_eq!(rates(plain, w.state(), a), (0, 0));
    record(plain, &mut w);
    assert!(
        !w.state()
            .history()
            .contains(&(a, MomentKey::LuxuryMonopoly))
    );
    let score = |s: &GameState, p| s.players().get(p).unwrap().ages.era_score;
    let initial = score(w.state(), a);
    record(&r, &mut w);
    assert_eq!(score(w.state(), a), initial + 3);
    w.player_mut(a).unwrap().complete_tech(ids.currency);
    let industry = r.industry.as_ref().unwrap().kind;
    assert!(economy::improvement_site(&r, w.state(), a, own, industry).is_ok());
    w.set_improvement_by(own, industry, Some(a));
    crate::progression::constructed_improvement(&r, &mut w, own);
    assert_eq!(score(w.state(), a), initial + 6);
    assert_eq!(rates(&r, w.state(), a), (10, 9));
    w.set_improvement(other, ids.plantation);
    assert_eq!(rates(&r, w.state(), a), (10, 0));
    let mut route = crate::state::TradeRoute {
        owner: b,
        origin: abroad,
        destination: home,
        trader_unit: UnitId::NONE,
        path: vec![],
        started_turn: 1,
        turns_remaining: 10,
    };
    w.add_trade_route(route.clone());
    assert_eq!(rates(&r, w.state(), a), (10, 0));
    route.owner = a;
    route.origin = home;
    route.destination = abroad;
    w.add_trade_route(route.clone());
    w.add_trade_route(route);
    assert_eq!(rates(&r, w.state(), a), (15, 0));
    w.damage_improvement_with_rules(&r, own);
    assert_eq!(rates(&r, w.state(), a), (0, 0));
    w.set_improvement_pillaged(own, false);
    record(&r, &mut w);
    assert_eq!(score(w.state(), a), initial + 6);
    let before = score(w.state(), b);
    w.add_envoys(b, m, 4);
    record(&r, &mut w);
    assert_eq!(score(w.state(), b), before + 1);
    assert_eq!(rates(&r, w.state(), a), (0, 0));
    assert_eq!(rates(&r, w.state(), b), (15, 0));
}

// Hold the final improvements fixed across the two observed handoffs.
// The game history does not date their actual construction.
#[test]
fn gotm_218_cocoa_handoffs() {
    let (r, ids) = enabled();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    player(&mut w, PlayerKind::Major);
    let c = player(&mut w, PlayerKind::Major);
    let found = |w: &mut WorldMut<'_>, owner, i| {
        lifecycle::apply_found_city(
            &r,
            ids,
            w,
            owner,
            UnitId::NONE,
            PlotId::new(i),
            String::new(),
        )
    };
    found(&mut w, a, 3733);
    found(&mut w, b, 1641);
    found(&mut w, c, 1969);
    let first = found(&mut w, b, 2482);
    let second = found(&mut w, c, 2057);
    let k = resource(&r, "cocoa");
    for (i, city, kind) in [
        (2313, first, ids.plantation),
        (1975, second, ids.plantation),
        (1972, second, r.industry.as_ref().unwrap().kind),
    ] {
        let site = PlotId::new(i);
        w.transfer_territory(city, site);
        w.set_resource(site, k);
        w.set_improvement(site, kind);
    }
    record(&r, &mut w);
    assert_eq!(rates(&r, w.state(), c), (5, 12));
    lifecycle::ownership::transfer(&r, &mut w, first, a, 50);
    assert_eq!(rates(&r, w.state(), a), (0, 0));
    lifecycle::ownership::transfer(&r, &mut w, second, a, 50);
    assert_eq!(rates(&r, w.state(), c), (0, 0));
    assert_eq!(rates(&r, w.state(), a), (25, 27));
    assert!(
        w.state()
            .history()
            .contains(&(a, MomentKey::LuxuryMonopoly))
    );
    assert!(!w.state().history().contains(&(a, MomentKey::Industry)));
}

#[test]
fn currency_and_new_deposits_report_enterprise_opportunities() {
    use crate::progression::{constructed_improvement, grant_technology};
    use crate::state::reports::EnterpriseOpportunity::{Corporation, Industry};
    let (r, ids) = enabled();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let mode = r.industry.as_ref().unwrap();
    let k = resource(&r, "cocoa");
    let [p, q, third] = [1972, 2058, 2056].map(PlotId::new);
    let city = lifecycle::apply_found_city(
        &r,
        ids,
        &mut w,
        a,
        UnitId::NONE,
        PlotId::new(2057),
        String::new(),
    );
    let notices = |w: &mut WorldMut<'_>| {
        w.take_progress()
            .filter_map(|d| match d {
                crate::state::Report::EnterpriseOpportunity {
                    player,
                    resource,
                    opportunity,
                } => {
                    assert_eq!((player, resource), (a, k));
                    Some(opportunity)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for site in [p, q, third] {
        if w.state().board().city_owner(site) != Some(city) {
            w.claim_plot_for_city(city, site);
        }
        w.set_resource(site, k);
    }
    w.set_improvement(p, ids.plantation);
    grant_technology(&r, &mut w, a, ids.currency);
    assert!(notices(&mut w).is_empty());
    w.set_improvement(q, ids.plantation);
    constructed_improvement(&r, &mut w, q);
    assert_eq!(notices(&mut w), [Industry(Some(q))]);
    w.set_improvement(p, mode.kind);
    constructed_improvement(&r, &mut w, p);
    assert!(notices(&mut w).is_empty());
    grant_technology(
        &r,
        &mut w,
        a,
        r.improvement(mode.corporation).prereq_tech.unwrap(),
    );
    assert!(notices(&mut w).is_empty());
    w.set_improvement(third, ids.plantation);
    constructed_improvement(&r, &mut w, third);
    assert_eq!(notices(&mut w), [Corporation(Some(third))]);
    w.set_improvement(p, mode.corporation);
    constructed_improvement(&r, &mut w, p);
    assert!(notices(&mut w).is_empty());
}
