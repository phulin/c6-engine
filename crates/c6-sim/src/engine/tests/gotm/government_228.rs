use super::*;
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, PolicyKind, UnitKind};
#[path = "government_228/climate.rs"]
mod climate;
#[path = "government_228/closing.rs"]
mod closing;
#[path = "government_228/growth.rs"]
mod growth;
#[path = "government_228/rates.rs"]
mod rates;
#[path = "government_228/sources.rs"]
mod sources;
#[path = "government_228/treasury.rs"]
mod treasury;
use crate::{
    diplomacy, economy,
    modifiers::{self, EvalContext},
    progression::government,
};
use c6_rules::{Channel, PolicySlotKind, TargetKind};

#[test]
fn founding_fathers_counts_empty_slots_and_keeps_wildcards_on_potala_loss() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let plot = PlotId::new(41);
    let potala = r
        .wonders
        .iter()
        .find(|v| v.key == "potala_palace")
        .unwrap()
        .kind;
    let slots = |s: &GameState| government::policy_slots(r, s, s.players().get(actor).unwrap());
    let favor = |s: &GameState| s.players().get(actor).unwrap().diplomatic_favor;
    w.player_mut(actor)
        .unwrap()
        .set_government(GovernmentKind::DigitalDemocracy);
    assert_eq!(slots(w.state()), [1, 1, 0, 8]);
    let start = favor(w.state());
    diplomacy::award_favor(&mut w);
    assert_eq!(favor(w.state()) - start, 12);
    w.complete_wonder(potala, city, plot);
    assert_eq!(slots(w.state()), [1, 1, 0, 9]);
    diplomacy::award_favor(&mut w);
    assert_eq!(favor(w.state()) - start, 25);
    // The second military card is in a wildcard. Losing a diplomatic
    // slot should not clear the entire wildcard class.
    let mut p = w.player_mut(actor).unwrap();
    p.insert_civic(c6_core::CivicKind::Craftsmanship);
    p.active_policies_mut()
        .extend([PolicyKind::Discipline, PolicyKind::Agoge]);
    let layout = government::Layout::before(r, w.state(), actor);
    w.set_wonder_pillaged(plot, true);
    layout.rebuild(&mut w);
    assert_eq!(slots(w.state()), [1, 1, 0, 8]);
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .active_policies
            .contains(&PolicyKind::Agoge)
    );
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::Trajan));
    assert_eq!(slots(w.state()), [1, 1, 3, 5]);
    diplomacy::award_favor(&mut w);
    assert_eq!(favor(w.state()) - start, 29);
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_policy_positions_and_city_culture() {
    let (d, mut state) = restored();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let cards = d["policies"].as_array().unwrap();
    let mut p = w.player_mut(actor).unwrap();
    p.set_government(GovernmentKind::DigitalDemocracy);
    p.active_policies_mut().clear();
    for card in cards {
        let key = match card["key"].as_str().unwrap() {
            "gov_democracy" => "democratic_legacy",
            key => key,
        };
        let def = r.policies.iter().find(|v| v.key == key).unwrap();
        p.active_policies_mut().push(def.kind);
    }
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    let placed = government::placements(r, s, p);
    assert_eq!(placed.len(), 11);
    for (row, card) in placed.iter().zip(cards) {
        assert_eq!(
            row.position.slot,
            match num(&card["slot"]) {
                0 => PolicySlotKind::Economic,
                1 => PolicySlotKind::Military,
                4 => PolicySlotKind::Wildcard,
                _ => unreachable!(),
            }
        );
    }
    // Replace one wildcard in a separate control. There are no Broadcast
    // Centers in this player’s cities. The five Film Studios have their
    // own building index even though they replace Broadcast Centers.
    let studio = r
        .buildings
        .iter()
        .find(|b| b.key == "film_studio")
        .unwrap()
        .kind;
    assert_eq!(
        p.cities
            .iter()
            .filter(|&&id| s.cities().get(id).unwrap().has_operating_building(studio))
            .count(),
        5
    );
    let city_favor = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .cities
            .iter()
            .map(|&id| {
                modifiers::sum_i32(
                    r,
                    s,
                    TargetKind::City,
                    Channel::DiplomaticFavor,
                    &EvalContext::for_city(actor, id),
                )
            })
            .sum::<i32>()
    };
    let before = city_favor(s);
    let campaign = r
        .policies
        .iter()
        .find(|p| p.key == "disinformation_campaign")
        .unwrap()
        .kind;
    let saved = p.active_policies[2];
    w.player_mut(actor).unwrap().active_policies_mut()[2] = campaign;
    assert_eq!(city_favor(w.state()), before);
    w.player_mut(actor).unwrap().active_policies_mut()[2] = saved;
    let routes = d["routes"].as_array().unwrap();
    let mut sent = 0;
    let mut international = 0;
    for route in routes {
        let path = route["path"].as_array().unwrap();
        let owner = |q: &Value| num(&d["end"]["plots"][num(q) as usize]["saved_owner"]);
        if owner(&path[0]) == 0 {
            sent += 1;
            international += usize::from(owner(path.last().unwrap()) != 0);
        }
        for bonus in route["bonuses"].as_array().unwrap() {
            assert_eq!(bonus[4], 0);
        }
        let leg = path.len() as u32 - 1;
        let step = (204 - num(&route["start"])) % (2 * leg);
        assert_eq!(num(&route["position"]), leg - leg.abs_diff(step));
        assert_eq!(route["forward"], step != 0 && step <= leg);
    }
    assert_eq!((routes.len(), sent, international), (21, 17, 14));

    // Supply just the foreign center and its completed Theater Square,
    // the district that contributes Culture to these two routes.
    let destination = crate::lifecycle::apply_found_city(
        &mut w,
        PlayerId::new(6),
        UnitId::NONE,
        PlotId::new(2395),
        String::new(),
    );
    let center = w.state().cities().get(destination).unwrap().districts[0];
    let mut theater = *w.state().districts().get(center).unwrap();
    theater.kind = DistrictKind::TheaterSquare;
    theater.plot = PlotId::new(2394);
    w.insert_district(theater);
    culture_resources(&d, &mut w);
    let mut government_culture = 0;
    let mut observed = [0; 3];
    for (c, e) in d["cities"].as_array().unwrap().iter().zip(
        d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["owner"] == 0),
    ) {
        assert_eq!(c["plot"], e["plot"]);
        for (total, t) in observed.iter_mut().zip(["201", "202", "203"]) {
            *total += num(&e["Culture"][t]);
        }
        let center = PlotId::new(num(&c["plot"]));
        let s = w.state();
        let (id, _) = s.city_at_plot(center).unwrap();
        let plots: Vec<_> = s.board().geometry().city_plots(center).collect();
        assert_eq!(plots.len(), 37);
        let mut workers = vec![];
        for (&plot, n) in plots.iter().zip(c["jobs"].as_array().unwrap()).skip(1) {
            if num(n) > 0 {
                assert_eq!(s.board().city_owner(plot), Some(id));
                workers.extend(std::iter::repeat_n(plot, num(n) as usize));
            }
        }
        assert_eq!(workers.len(), num(&c["pop"]) as usize);
        w.edit_city(id, |city| city.worked_plots = workers);
        let flat = |s: &GameState| {
            modifiers::sum_yields(
                r,
                s,
                TargetKind::City,
                Channel::YieldFlat,
                &EvalContext::for_city(actor, id),
            )
            .culture
        };
        let with = flat(w.state());
        w.player_mut(actor)
            .unwrap()
            .set_government(GovernmentKind::Chiefdom);
        let delta = with - flat(w.state());
        w.player_mut(actor)
            .unwrap()
            .set_government(GovernmentKind::DigitalDemocracy);
        let specialties = c["districts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|district| {
                district["complete"] == true
                    && !matches!(
                        district["type"].as_str(),
                        Some("DISTRICT_AQUEDUCT" | "DISTRICT_NEIGHBORHOOD")
                    )
            })
            .count();
        assert_eq!(delta, specialties as i32 * 200);
        government_culture += delta;
        if matches!(num(&c["plot"]), 3750 | 3991) {
            for b in [
                BuildingKind::Monument,
                r.buildings.iter().find(|b| b.key == "grove").unwrap().kind,
            ] {
                economy::create_building(&mut w, id, b);
            }
            let route = routes
                .iter()
                .find(|row| row["path"][0] == c["plot"])
                .unwrap();
            let path: Vec<_> = route["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|q| PlotId::new(num(q)))
                .collect();
            assert_eq!(path.last(), Some(&PlotId::new(2395)));
            let trader_unit = spawn_unit(
                &mut w,
                actor,
                UnitKind::Trader,
                path[num(&route["position"]) as usize],
                None,
            );
            w.add_trade_route(crate::state::TradeRoute {
                origin: id,
                destination,
                owner: actor,
                trader_unit,
                path,
                started_turn: num(&route["start"]),
                turns_remaining: 0,
            });
            let trade = |s: &GameState| economy::trade::city_trade_route_yields(r, s, id).culture;
            assert_eq!(trade(w.state()), 300);
            let market = r
                .policies
                .iter()
                .find(|p| p.key == "market_economy")
                .unwrap()
                .kind;
            let position = w
                .state()
                .players()
                .get(actor)
                .unwrap()
                .active_policies
                .iter()
                .position(|&p| p == market)
                .unwrap();
            w.player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .remove(position);
            assert_eq!(trade(w.state()), 100);
            w.player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .insert(position, market);
            let output = |s: &GameState| economy::city_yields(r, s, id).culture / 100;
            // Hold happiness at Ecstatic across both samples.
            w.edit_city(id, |city| city.luxury_amenities = 12);
            assert_eq!(output(w.state()), num(&e["Culture"]["203"]) as i32);
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::Chiefdom);
            assert_eq!(output(w.state()), num(&e["Culture"]["202"]) as i32);
            if c["plot"] == 3991 {
                let s = w.state();
                let city = s.cities().get(id).unwrap();
                let plots = std::iter::once(&center)
                    .chain(city.worked_plots.iter())
                    .map(|&q| economy::plot_yields(r, s, q, Some(actor)).culture)
                    .sum::<i32>();
                assert_eq!(plots, 1900);
                let net = economy::city_net_amenities(r, s, id);
                w.edit_city(id, |c| c.luxury_amenities = (12 + 3 - net) as _);
                assert_eq!(output(w.state()), num(&e["Culture"]["201"]) as i32);
            }
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::DigitalDemocracy);
        }
        if c["plot"] == 4090 {
            // Supply full loyalty and Ecstatic happiness for both samples.
            for b in [
                BuildingKind::Monument,
                r.buildings.iter().find(|b| b.key == "grove").unwrap().kind,
            ] {
                economy::create_building(&mut w, id, b);
            }
            w.edit_city(id, |city| city.luxury_amenities = 10);
            let output = |s: &GameState| economy::city_yields(r, s, id).culture / 100;
            assert_eq!(output(w.state()), num(&e["Culture"]["203"]) as i32);
            assert_eq!(
                works::owner_output(r, w.state(), w.state().cities().get(id).unwrap())
                    .0
                    .culture,
                400
            );
            w.edit_works(id, |v| v.clear());
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::Chiefdom);
            assert_eq!(output(w.state()), num(&e["Culture"]["202"]) as i32);
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::DigitalDemocracy);
        }
    }
    assert_eq!(observed, [1078, 1100, 1267]);
    assert_eq!(government_culture, 10000);
    // Only the identity of the suzerain matters for the two policy rates.
    for suzerain in d["suzerains"].as_array().unwrap() {
        let minor = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            d["end"]["plots"].as_array().unwrap().len(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        if let Some(id) = suzerain.as_u64() {
            w.add_envoys(PlayerId::new(id as _), minor, 3);
        }
    }
    let rates = modifiers::sum_yields(
        r,
        w.state(),
        TargetKind::Player,
        Channel::LocalYieldPercent,
        &EvalContext::for_player(actor),
    );
    assert_eq!((rates.culture, rates.science), (20, 20));
}

#[test]
#[ignore = "requires the prepared 228 pair with power and festivals"]
fn gotm_228_studio_power_and_festivals() {
    let (d, mut state) = restored();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let cards = d["policies"].as_array().unwrap();
    let mut p = w.player_mut(actor).unwrap();
    p.set_government(GovernmentKind::DigitalDemocracy);
    p.active_policies_mut().clear();
    for card in cards {
        let key = match card["key"].as_str().unwrap() {
            "gov_democracy" => "democratic_legacy",
            key => key,
        };
        let def = r.policies.iter().find(|v| v.key == key).unwrap();
        p.active_policies_mut().push(def.kind);
    }
    let routes = d["routes"].as_array().unwrap();
    // Restore the districts paying route Culture, Science and Faith.
    use c6_rules::CityState;
    for index in 8..=19 {
        let minor = w.add_player(Player::new(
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
        assert_eq!(minor, PlayerId::new(index));
        let kind = match index {
            8 => CityState::BandarBrunei,
            9 => CityState::Armagh,
            10 => CityState::Kabul,
            11 => CityState::Muscat,
            13 => CityState::Taruga,
            14 => CityState::Jerusalem,
            16 => CityState::Nazca,
            17 => CityState::Akkad,
            19 => CityState::Mogadishu,
            15 => CityState::VaticanCity,
            _ => continue,
        };
        w.player_mut(minor).unwrap().set_city_state(Some(kind));
    }
    for (owner, q, t) in [
        (6, 2395, Some(2394)),
        (6, 2560, Some(2643)),
        (4, 1247, Some(1162)),
        (8, 1736, None),
        (7, 2220, None),
        (13, 2237, None),
        (15, 3568, None),
    ] {
        assert_eq!(d["end"]["plots"][q as usize]["saved_owner"], owner);
        let destination = crate::lifecycle::apply_found_city(
            &mut w,
            PlayerId::new(owner),
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        );
        let campus = match q {
            2395 => Some(2309),
            2560 => Some(2559),
            2220 => Some(2134),
            _ => None,
        };
        let holy = match q {
            2560 => Some(2558),
            1247 => Some(1161),
            3568 => Some(3482),
            _ => None,
        };
        let religious = if q == 1247 {
            r.districts.iter().find(|d| d.key == "lavra").unwrap().kind
        } else {
            DistrictKind::HolySite
        };
        for (kind, plot) in [
            (DistrictKind::TheaterSquare, t),
            (DistrictKind::Campus, campus),
            (religious, holy),
        ] {
            let Some(plot) = plot else { continue };
            let center = w.state().cities().get(destination).unwrap().districts[0];
            let mut district = *w.state().districts().get(center).unwrap();
            district.kind = kind;
            district.plot = PlotId::new(plot);
            w.insert_district(district);
        }
    }

    use c6_rules::great_people::actions::Legacy;
    assert_eq!(d["leonardo_turn"], 168);
    let mausoleum = d["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["plot"] == 3750 && e["owner"] == 0)
        .unwrap();
    assert_eq!(mausoleum["WondersConstructed"]["155"], 1);
    // Restore Groves before sampling any city. The Preserve at 4001
    // benefits the neighboring city's citizen working 4085.
    let grove = r.buildings.iter().find(|v| v.key == "grove").unwrap().kind;
    for city in d["cities"].as_array().unwrap() {
        assert_eq!(city["workshop_culture"], 6);
        let (id, _) = w
            .state()
            .city_at_plot(PlotId::new(num(&city["plot"])))
            .unwrap();
        for (field, building) in [
            ("grove_site", grove),
            (
                "sanctuary_site",
                r.buildings
                    .iter()
                    .find(|v| v.key == "sanctuary")
                    .unwrap()
                    .kind,
            ),
        ] {
            if let Some(site) = city[field].as_u64() {
                economy::create_building(&mut w, id, building);
                assert_eq!(
                    w.state().cities().get(id).unwrap().building_plot(building),
                    Some(PlotId::new(site as u32))
                );
            }
        }
    }
    culture_resources(&d, &mut w);
    // Supply both permanent grants. The save establishes their sum,
    // without identifying the Industrial Zone used for either activation.
    w.retire_person(actor, Legacy::WorkshopCulture);
    w.retire_person(actor, Legacy::AdditionalWorkshopCulture);
    treasury::restore_amenities(&d, &mut w);
    let mut checked = 0;
    for c in d["cities"].as_array().unwrap() {
        let e = d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["uid"] == c["uid"])
            .unwrap();
        let center = PlotId::new(num(&c["plot"]));
        let s = w.state();
        let (id, _) = s.city_at_plot(center).unwrap();
        let plots: Vec<_> = s.board().geometry().city_plots(center).collect();
        assert_eq!(plots.len(), 37);
        let mut workers = vec![];
        for (&plot, n) in plots.iter().zip(c["jobs"].as_array().unwrap()).skip(1) {
            if num(n) > 0 {
                assert_eq!(s.board().city_owner(plot), Some(id));
                workers.extend(std::iter::repeat_n(plot, num(n) as usize));
            }
        }
        assert_eq!(workers.len(), num(&c["pop"]) as usize);
        w.edit_city(id, |city| city.worked_plots = workers);

        for (key, load) in c["power"]["loads"].as_object().into_iter().flatten() {
            let key = key.strip_prefix("BUILDING_").unwrap().to_ascii_lowercase();
            let b = r.buildings.iter().find(|b| b.key == key).unwrap();
            assert_eq!(u32::from(b.power_demand), num(load));
            if !w.state().cities().get(id).unwrap().has_building(b.kind) {
                economy::create_building(&mut w, id, b.kind);
            }
        }
        for (key, kind) in [
            ("BUILDING_MONUMENT", BuildingKind::Monument),
            ("BUILDING_WORKSHOP", BuildingKind::Workshop),
        ] {
            if c["buildings"].as_array().unwrap().iter().any(|k| k == key) {
                economy::create_building(&mut w, id, kind);
            }
        }
        if c["power"].is_object() {
            w.edit_city(id, |city| {
                city.refresh_power_demand(r);
                city.power_supplied = num(&c["power"]["delivered"]) as u16
            });
            assert_eq!(
                economy::power::fully_powered(r, w.state(), w.state().cities().get(id).unwrap()),
                matches!(num(&c["plot"]), 3329 | 3662 | 3586)
            );
        }
        let mut count = 0;
        for route in routes.iter().filter(|row| row["path"][0] == c["plot"]) {
            count += 1;
            let path: Vec<_> = route["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|q| PlotId::new(num(q)))
                .collect();
            let destination = w.state().city_at_plot(*path.last().unwrap()).unwrap().0;
            let trader_unit = spawn_unit(
                &mut w,
                actor,
                UnitKind::Trader,
                path[num(&route["position"]) as usize],
                None,
            );
            w.add_trade_route(crate::state::TradeRoute {
                origin: id,
                destination,
                owner: actor,
                trader_unit,
                path,
                started_turn: num(&route["start"]),
                turns_remaining: 0,
            });
        }
        let (expected, trade_culture) = match num(&c["plot"]) {
            2741 => (3, 900),
            3662 | 2912 | 3750 | 3991 => (1, 300),
            3329 => (1, 0),
            4009 => (2, 200),
            4169 | 3657 | 4090 => (0, 0),
            2578 => (2, 500),
            2905 => (2, 300), // One domestic and one international route.
            _ => (1, 200),
        };
        assert_eq!(count, expected);
        let trade = |s: &GameState| economy::trade::city_trade_route_yields(r, s, id).culture;
        assert_eq!(trade(w.state()), trade_culture);

        let output = |s: &GameState| economy::city_yields(r, s, id).culture / 100;
        if let Some(ticks) = c["festival_q8"].as_i64() {
            let city = w.state().cities().get(id).unwrap();
            assert!(works::themed(
                r,
                city,
                Venue::Building(r.archaeology.unwrap().museum)
            ));
            assert_eq!(ticks, if c["plot"] == 2741 { 5858 } else { 3416 });
            assert_eq!(output(w.state()), if c["plot"] == 2741 { 93 } else { 121 });
            w.edit_city(id, |city| {
                city.project_yields_q8[c6_rules::ProjectYield::Culture as usize] = ticks as i32
            });
        }
        let saved = num(&e["Culture"]["203"]) as i32;
        assert_eq!(output(w.state()), saved, "{center:?}");
        // Each of these citizens works beside another city's Grove.
        for (recipient, source, tiles) in [
            (2912, 2916, &[3082][..]),
            (3329, 3586, &[3331]),
            (3657, 3991, &[3825, 3826]),
            (4169, 3750, &[4085]),
        ] {
            if c["plot"] != recipient {
                continue;
            }
            let source = w.state().city_at_plot(PlotId::new(source)).unwrap().0;
            let before = economy::city_yields(r, w.state(), id).culture;
            let yields = |s: &GameState| {
                tiles
                    .iter()
                    .map(|&i| {
                        let plot = PlotId::new(i);
                        assert!(s.cities().get(id).unwrap().worked_plots.contains(&plot));
                        economy::plot_yields(r, s, plot, Some(actor)).culture
                    })
                    .sum::<i32>()
            };
            let full = yields(w.state());
            w.pillage_building(source, grove);
            assert_eq!(full - yields(w.state()), 200 * tiles.len() as i32);
            assert!(economy::city_yields(r, w.state(), id).culture < before);
            if recipient == 4169 {
                assert_eq!((full, output(w.state())), (400, 21));
            }
            w.add_city_building(source, grove);
            assert_eq!(output(w.state()), saved);
        }
        if c["plot"] == 2912 {
            let plot = PlotId::new(2745);
            let city = w.state().cities().get(id).unwrap();
            assert_eq!(city.worked_plots.iter().filter(|&&p| p == plot).count(), 2);
            assert_eq!(
                economy::yields::developed_yields(r, w.state(), plot, actor).culture,
                200
            );
        }
        if c["plot"] == 2741 {
            assert_eq!(
                (num(&e["Population"]["202"]), num(&e["Population"]["203"])),
                (14, 13)
            );
            // The incoming domestic route is added later, with 2905.
            for origin in [2237, 2560] {
                let route = routes.iter().find(|row| row["path"][0] == origin).unwrap();
                let path: Vec<_> = route["path"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|q| PlotId::new(num(q)))
                    .collect();
                assert_eq!(path.last(), Some(&center));
                let (from, city) = w.state().city_at_plot(path[0]).unwrap();
                let owner = city.owner;
                let trader_unit = spawn_unit(
                    &mut w,
                    owner,
                    UnitKind::Trader,
                    path[num(&route["position"]) as usize],
                    None,
                );
                w.add_trade_route(crate::state::TradeRoute {
                    origin: from,
                    destination: id,
                    owner,
                    trader_unit,
                    path,
                    started_turn: num(&route["start"]),
                    turns_remaining: 0,
                });
            }
            assert_eq!(trade(w.state()), 900);
            w.pillage_building(id, BuildingKind::Workshop);
            assert_eq!(output(w.state()), 113);
            w.edit_city(id, |city| city.power_supplied = city.required_power(r));
            assert_eq!(output(w.state()), 118);
            w.edit_city(id, |city| city.power_supplied = 0);
            w.add_city_building(id, BuildingKind::Workshop);
        }
        if matches!(num(&c["plot"]), 3586 | 4169 | 4009 | 3657) {
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::Chiefdom);
            assert_eq!(
                output(w.state()),
                num(&e["Culture"]["202"]) as i32,
                "{center:?}"
            );
            w.player_mut(actor)
                .unwrap()
                .set_government(GovernmentKind::DigitalDemocracy);
        }
        checked += 1;
    }
    assert_eq!(checked, 15);
    rates::check(&d, &mut w);
    let id = w.state().city_at_plot(PlotId::new(2741)).unwrap().0;
    assert_eq!(
        economy::trade::city_trade_route_yields(r, w.state(), id).culture,
        900
    );
    assert_eq!(economy::city_yields(r, w.state(), id).culture / 100, 120);

    // Isolate the Bull Moose bonus on the worked pasture west of Petra.
    let plot = PlotId::new(3149);
    let culture = |s: &GameState| economy::plot_yields(r, s, plot, Some(actor)).culture;
    assert_eq!(culture(w.state()), 200);
    w.set_wonder_pillaged(PlotId::new(3150), true);
    assert_eq!(culture(w.state()), 200);
    w.destroy_wonder(PlotId::new(3150));
    assert_eq!(culture(w.state()), 0);
}

#[test]
fn disinformation_credits_operating_broadcast_centers_only() {
    let r = stock_rules();
    for (leader, key, expected) in [
        (Leader::BullMoose, "film_studio", 0),
        (Leader::Trajan, "broadcast_center", 3),
    ] {
        let (mut state, actor, city) = grassland_city();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let policy = r
            .policies
            .iter()
            .find(|p| p.key == "disinformation_campaign")
            .unwrap()
            .kind;
        let b = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
        let mut p = w.player_mut(actor).unwrap();
        p.set_leader(Some(leader));
        p.active_policies_mut().push(policy);
        let favor = |s: &GameState| s.players().get(actor).unwrap().diplomatic_favor;
        let start = favor(w.state());
        diplomacy::award_favor(&mut w);
        let base = favor(w.state()) - start;
        w.add_city_building(city, b);
        diplomacy::award_favor(&mut w);
        assert_eq!(favor(w.state()) - start, 2 * base + expected);
        w.pillage_building(city, b);
        diplomacy::award_favor(&mut w);
        assert_eq!(favor(w.state()) - start, 3 * base + expected);
    }
}

#[test]
fn bull_moose_checks_wonder_completion_even_when_the_building_needs_repair() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let plot = PlotId::new(41);
    let subject = PlotId::new(40);
    let kind = r.wonders.iter().find(|v| v.key == "petra").unwrap().kind;
    let mut ctx = EvalContext::for_city(actor, city);
    ctx.plot.id = Some(subject);
    let adjacent = |s: &GameState| {
        modifiers::predicate_matches(r, s, &ctx, &c6_rules::Predicate::AdjacentOwnedWonder)
    };
    w.place_wonder_site(crate::state::WonderSite {
        kind,
        city,
        plot,
        connections: [None; 2],
    });
    assert!(!adjacent(w.state()));
    w.complete_wonder(kind, city, plot);
    assert!(adjacent(w.state()));
    w.set_wonder_pillaged(plot, true);
    assert_eq!(w.state().operating_wonder_city(kind), None);
    assert!(adjacent(w.state()));
    w.destroy_wonder(plot);
    assert!(!adjacent(w.state()));
}

#[test]
fn preserve_buildings_require_a_commissioned_location_at_the_adjacent_site() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    let grove = r.buildings.iter().find(|v| v.key == "grove").unwrap();
    let sanctuary = r.buildings.iter().find(|v| v.key == "sanctuary").unwrap();
    district.kind = grove.district;
    district.plot = PlotId::new(42);
    w.claim_plot_for_city(city, district.plot);
    w.insert_district(district);
    let subject = PlotId::new(41);
    w.edit_city(city, |c| c.engineers.appeal = 5);
    let output = |s: &GameState| economy::plot_yields(r, s, subject, Some(actor));
    let base = output(w.state());
    economy::create_building(&mut w, city, grove.kind);
    economy::create_building(&mut w, city, sanctuary.kind);
    let full = output(w.state());
    assert_eq!(
        (full.culture - base.culture, full.science - base.science),
        (200, 200)
    );
    w.edit_city(city, |c| c.building_plots.retain(|&(k, _)| k != grove.kind));
    assert_eq!(
        (output(w.state()).culture, output(w.state()).science),
        (base.culture, full.science)
    );
    w.pillage_building(city, sanctuary.kind);
    assert_eq!(output(w.state()), base);
    district.kind = DistrictKind::TheaterSquare;
    district.plot = PlotId::new(39);
    w.insert_district(district);
    assert_eq!(
        economy::yields::developed_yields(r, w.state(), district.plot, actor).culture,
        200
    );
}

fn culture_resources(d: &Value, w: &mut crate::WorldMut<'_>) {
    let r = stock_rules();
    for (q, key) in [
        (3822, "marble"),
        (3666, "coffee"),
        (3583, "coffee"),
        (3654, "coffee"),
    ] {
        assert_eq!(
            d["end"]["plots"][q]["r"],
            format!("RESOURCE_{}", key.to_uppercase())
        );
        w.set_resource(
            PlotId::new(q as u32),
            r.resources.iter().find(|v| v.key == key).unwrap().kind,
        );
    }
}
