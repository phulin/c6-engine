//! Chicago's first naval unit and American trade grants.
use super::*;
use crate::{SimRuntime, economy::trade, progression::great_people as gp};
use c6_rules::{DistrictRole, great_people::individuals};
use c6_state::{Delta, MomentKey};

fn recruit(w: &mut WorldMut<'_>, name: &str, cost: i32, patronage: bool) -> UnitId {
    let r = stock_rules().0;
    let (person, def) = individuals().find(|(_, d)| d.key == name).unwrap();
    gp::initialize(r, w);
    w.edit_great_people(|g| {
        let offer = g.current[def.class as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = cost;
    });
    let order = if patronage {
        gp::Order::Patronize(person, gp::Currency::Gold)
    } else {
        w.change_person_points(A, def.class, cost * 100);
        gp::Order::Recruit(person)
    };
    gp::validate(r, w.state(), A, order).unwrap();
    gp::apply(r, w, A, order);
    let entry = w.state().great_people().past.last().unwrap();
    assert_eq!((entry.person, entry.cost), (person, cost));
    entry.recipient.unwrap().1
}

fn add_seat(w: &mut WorldMut<'_>, kind: PlayerKind) -> PlayerId {
    let (r, i) = stock_rules();
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        kind,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ))
}

#[test]
fn zhou_daguan_ties_then_takes_the_lead_and_surveys_before_opening_borders() {
    use c6_state::intelligence::{Contact, Gossip, Occurrence};
    let (r, i) = stock_rules();
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let rival = add_seat(&mut w, PlayerKind::Major);
    let minor = add_seat(&mut w, PlayerKind::CityState);
    w.player_mut(minor)
        .unwrap()
        .set_city_state(Some(c6_rules::CityState::Taruga));
    let plot = PlotId::new(36);
    crate::lifecycle::apply_found_city(r, i, &mut w, minor, UnitId::NONE, plot, String::new());
    w.set_met(A, minor);
    w.set_met(rival, minor);
    w.set_met(A, rival);
    w.edit_intelligence(|intel| {
        intel.record(
            rival,
            A,
            Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
    // Synthetic counts put the first grant exactly at a tie.
    w.add_envoys(A, minor, 2);
    w.add_envoys(rival, minor, 2);
    crate::diplomacy::give_free_envoy(r, &mut w, rival, minor);
    assert!(w.state().diplomacy().has_open_borders(minor, rival));
    let unit = recruit(&mut w, "zhou_daguan", 310, false);
    w.move_unit(unit, plot);
    let rt = SimRuntime::rebuild(w.state());
    let start = w.pending_changes().entries().len();
    let stock = w.state().players().get(A).unwrap().envoys_available;
    gp::actions::prepare(i, r, w.state(), &rt, A, unit)
        .unwrap()
        .apply(r, i, &mut w, &rt, A, &mut vec![]);
    let s = w.state();
    assert_eq!(s.players().get(A).unwrap().envoys_available, stock);
    assert_eq!(s.effective_envoys(A, minor), 5);
    assert_eq!(s.suzerain(minor), Some(A));
    assert!(s.diplomacy().has_open_borders(minor, A));
    assert!(!s.diplomacy().has_open_borders(minor, rival));
    let grants = s
        .intelligence()
        .occurrences()
        .iter()
        .filter(|event| {
            matches!(event, Occurrence::Incident(item)
            if item.kind == Gossip::Influence && item.subject == A && item.other == Some(minor))
        })
        .count();
    assert_eq!(grants, 3);
    let sequence: Vec<_> = w.pending_changes().entries()[start..]
        .iter()
        .filter_map(|d| match d {
            Delta::DiplomacyChanged { a: A, b } if *b == minor => Some("token"),
            Delta::SharedSightChanged {
                donor,
                viewer,
                added: false,
            } if *donor == minor && *viewer == rival => Some("withdraw"),
            Delta::DiplomacyChanged { a, b } if *a == minor && *b == rival => Some("close"),
            Delta::SharedSightChanged {
                donor,
                viewer: A,
                added: true,
            } if *donor == minor => Some("share"),
            Delta::MapSurveyed { player: A } => Some("survey"),
            Delta::DiplomacyChanged { a, b: A } if *a == minor => Some("open"),
            _ => None,
        })
        .collect();
    assert_eq!(
        sequence,
        [
            "token", "withdraw", "close", "token", "share", "survey", "open", "token"
        ]
    );
}

#[test]
fn trade_grants_expand_capacity_before_training_and_pay_both_foreign_endpoints() {
    let (r, i) = stock_rules();
    for (name, role, trader) in [
        ("zheng_he", DistrictRole::Harbor, true),
        ("marco_polo", DistrictRole::CommercialHub, true),
        ("zhang_qian", DistrictRole::CommercialHub, false),
    ] {
        let (mut state, actor, host) = grassland_city();
        assert_eq!(actor, A);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let other = add_seat(&mut w, PlayerKind::Major);
        let site = PlotId::new(41);
        if role == DistrictRole::Harbor {
            w.set_terrain(site, Terrain::Coast, false);
            w.set_feature(site, Feature::Lake);
        }
        complete_site(&mut w, host, site, role);
        let origin = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            other,
            UnitId::NONE,
            PlotId::new(36),
            String::new(),
        );
        let merchant = crate::world::spawn_unit(r, &mut w, other, i.trader, PlotId::new(36), None);
        w.add_trade_route(c6_state::TradeRoute {
            origin,
            destination: host,
            owner: other,
            trader_unit: merchant,
            path: (36..=40).map(PlotId::new).collect(),
            started_turn: 1,
            turns_remaining: 10,
        });
        let unit = recruit(&mut w, name, 120, false);
        w.move_unit(unit, site);
        let income = |s: &GameState| {
            [origin, host].map(|city| trade::city_trade_route_yields(r, s, city).gold)
        };
        let before = income(w.state());
        let cap = trade::trade_capacity(r, w.state(), A);
        let rt = SimRuntime::rebuild(w.state());
        let start = w.pending_changes().entries().len();
        gp::actions::prepare(i, r, w.state(), &rt, A, unit)
            .unwrap()
            .apply(r, i, &mut w, &rt, A, &mut vec![]);
        let changes = &w.pending_changes().entries()[start..];
        let capacity = changes
            .iter()
            .position(|d| matches!(d, Delta::PlayerChanged { player: A }))
            .unwrap();
        let local = changes
            .iter()
            .position(|d| matches!(d, Delta::CityChanged { city } if *city == host))
            .unwrap();
        let grant = changes.iter().position(|d| {
            matches!(d, Delta::UnitSpawned { owner: A, plot, id, .. }
            if *plot == PlotId::new(40) && w.state().units().get(*id).unwrap().kind == i.trader)
        });
        assert!(capacity < local);
        assert_eq!(grant.is_some(), trader);
        if let Some(grant) = grant {
            assert!(capacity < grant && grant < local);
        }
        assert_eq!(trade::trade_capacity(r, w.state(), A), cap + 1);
        assert_eq!(income(w.state()), before.map(|gold| gold + 200), "{name}");
    }
}

#[test]
#[ignore = "requires GOTM 228 first sea unit and patronage moments"]
fn gotm_228_chicago_first_ship_and_five_buildings() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let record = &d["chicago"];
    let signals = d["taruga_signals"].as_array().unwrap();
    assert_eq!(signals.iter().filter(|t| num(t) == 125).count(), 3);
    assert_eq!(d["recruitment"][3]["person"], "zhou_daguan");
    assert_eq!(d["recruitment"][3]["turn"], 122);
    // Supply only the first scientific threshold. Neither the source
    // of the three signals nor the active delegation is saved here.
    let taruga = (8..=13)
        .map(|_| add_seat(&mut w, PlayerKind::CityState))
        .last()
        .unwrap();
    assert_eq!(taruga, PlayerId::new(13));
    w.player_mut(taruga)
        .unwrap()
        .set_city_state(Some(c6_rules::CityState::Taruga));
    let city = &d["cities"][10];
    let center = PlotId::new(num(&record["gold"][1]));
    let counts = &report(&d, city)["DistrictsConstructed"];
    assert_eq!(counts["126"], 1);
    assert_eq!(counts["132"], 1);
    assert_eq!(counts["133"], 3);
    assert_eq!(center, PlotId::new(3750));
    assert_eq!(city["districts"][0]["plot"], 3665);
    assert_eq!(d["start"]["plots"][3665]["lk"], true);
    w.remember_moment(PlayerId::new(5), MomentKey::FirstShip);
    for n in [0, 2, 3, 8, 9, 10] {
        let row = &d["cities"][n];
        w.set_turn(num(&row["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        );
    }
    for (center, plot, role) in [
        (2905, 2737, DistrictRole::TheaterSquare),
        (2916, 3086, DistrictRole::Campus),
    ] {
        let city = w.state().city_at_plot(PlotId::new(center)).unwrap().0;
        let tile = PlotId::new(plot);
        w.transfer_territory(city, tile);
        w.set_feature(tile, Feature::None);
        complete_site(&mut w, city, tile, role);
    }
    let row = &d["recruitment"][5];
    w.set_turn(num(&row["turn"]));
    w.set_met(A, taruga);
    w.add_envoys(A, taruga, 1);
    w.set_world_era(c6_rules::Era::Medieval);
    // Supply a half-price point balance to exercise the threshold. Only
    // the currency and the qualifying award are recorded, not the debit.
    w.change_person_points(A, c6_rules::GreatPersonClass::Admiral, 6000);
    let initial_gold = (d["graphs"]["TOTALGOLD"][125][1].as_f64().unwrap() * 100.) as i64;
    w.player_mut(A).unwrap().set_gold(initial_gold);
    w.player_mut(A).unwrap().set_era(c6_rules::Era::Industrial);
    let score = |s: &GameState| crate::lifecycle::live_score(r, s, A);
    let start = score(w.state());
    let museum = r
        .buildings
        .iter()
        .find(|b| b.key == "museum_art")
        .unwrap()
        .kind;
    // Replay the recorded creation signals, without assigning funding,
    // district orders or a particular Great Engineer to the walls.
    let completions = &record["buildings"];
    for (n, kind) in [
        museum,
        i.library,
        i.monument,
        i.medieval_walls,
        i.ancient_walls,
    ]
    .into_iter()
    .enumerate()
    {
        if n == 3 {
            let id = recruit(
                &mut w,
                row["person"].as_str().unwrap(),
                num(&row["cost"]) as i32,
                true,
            );
            let u = w.state().units().get(id).unwrap();
            assert_eq!((u.kind, u.plot), (i.great_admiral, center));
            assert!(u.movement.is_zero() && u.has_moved);
            assert_eq!(w.state().players().get(A).unwrap().gold, 65901);
            assert!(w.state().history().contains(&(A, MomentKey::FirstShip)));
            assert_eq!(
                score(w.state()).era_score - start.era_score,
                num(&record["sea"][2]) + num(&record["gold"][2])
            );
        }
        let site = PlotId::new(num(&completions[n][0]));
        let host = w.state().city_at_plot(site).unwrap().0;
        let key = match n {
            3 => "CASTLE".to_owned(),
            4 => "WALLS".to_owned(),
            _ => r.building(kind).key.to_ascii_uppercase(),
        };
        assert_eq!(completions[n][1], format!("BUILDING_{key}"));
        let yields = |s: &GameState| economy::yields::city_output_whole(r, s, host);
        let base = yields(w.state());
        economy::create_building(r, &mut w, host, kind);
        let after = yields(w.state());
        if n == 0 {
            let culture = &report(&d, &d["cities"][2])["Culture"];
            assert_eq!(
                after[4] - base[4],
                (num(&culture["127"]) - num(&culture["126"])) as i32
            );
        } else if n == 1 {
            let science = &report(&d, &d["cities"][3])["Science"];
            assert_eq!(after[3] - base[3], 3);
            for turn in 127..=130 {
                assert_eq!(num(&science[turn.to_string()]), num(&science["126"]) + 3);
            }
            w.remove_envoys(A, taruga, 1);
            assert_eq!(yields(w.state())[3] - base[3], 2);
            w.add_envoys(A, taruga, 1);
        } else if n >= 3 {
            assert_eq!(base, after);
        }
    }
    let end = score(w.state());
    assert_eq!(end.buildings - start.buildings, 5);
    assert_eq!(end.great_people - start.great_people, 1);
    assert_eq!(
        end.total() - start.total(),
        (num(&d["turns"][126]["score"]) - num(&d["turns"][125]["score"])) as i32
    );
}

#[test]
fn medici_waits_for_a_blocked_bank_and_registers_at_completion() {
    use crate::progression::works;
    use c6_state::works::Venue;
    let (r, i) = stock_rules();
    let (mut state, _, host) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let hub = PlotId::new(41);
    complete_site(&mut w, host, hub, DistrictRole::CommercialHub);
    let unit = recruit(&mut w, "giovanni_de_medici", 310, false);
    w.move_unit(unit, hub);
    w.set_fallout(hub, 5);
    let rt = SimRuntime::rebuild(w.state());
    gp::actions::prepare(i, r, w.state(), &rt, A, unit)
        .unwrap()
        .apply(r, i, &mut w, &rt, A, &mut vec![]);
    let venue = Venue::Building(i.bank);
    let c = w.state().cities().get(host).unwrap();
    assert_eq!(c.medici_bank, Some(i.bank));
    assert!(!c.has_building(i.bank));
    assert_eq!(works::slots(r, c, i.bank), 0);
    assert!(!works::city_slots(r, w.state(), c).any(|s| s.venue == venue));
    complete_site(&mut w, host, PlotId::new(39), DistrictRole::TheaterSquare);
    economy::create_building(r, &mut w, host, i.amphitheater);
    w.set_fallout(hub, 0);
    for k in [i.market, i.bank] {
        economy::create_building(r, &mut w, host, k);
    }
    let c = w.state().cities().get(host).unwrap();
    assert!(
        c.venues
            .ends_with(&[Venue::Building(i.amphitheater), venue])
    );
    assert_eq!(works::slots(r, c, i.bank), 2);
    w.pillage_building(host, i.bank);
    assert_eq!(
        works::slots(r, w.state().cities().get(host).unwrap(), i.bank),
        2
    );
    w.remove_city_building(host, i.bank);
    assert_eq!(
        works::slots(r, w.state().cities().get(host).unwrap(), i.bank),
        0
    );
    economy::create_building(r, &mut w, host, i.bank);
    let c = w.state().cities().get(host).unwrap();
    assert_eq!(
        works::city_slots(r, w.state(), c)
            .filter(|s| s.venue == venue)
            .count(),
        2
    );
}

#[test]
fn medici_refunds_the_whole_queued_bank_account_but_does_not_repair_it() {
    use c6_state::ProductionOrder;
    let (r, i) = stock_rules();
    for (queued, invested, erased) in [
        (true, 0, false),
        (true, 200, false),
        (true, 200, true),
        (false, 200, false),
    ] {
        let (mut state, _, host) = grassland_city();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let hub = PlotId::new(41);
        complete_site(&mut w, host, hub, DistrictRole::CommercialHub);
        for kind in [i.market, i.bank] {
            economy::create_building(r, &mut w, host, kind);
        }
        let minor = add_seat(&mut w, PlayerKind::CityState);
        w.player_mut(minor)
            .unwrap()
            .set_city_state(Some(c6_rules::CityState::Ayutthaya));
        w.set_met(A, minor);
        w.add_envoys(A, minor, 3);
        w.pillage_building(host, i.bank);
        w.set_world_era(c6_rules::Era::Renaissance);
        let item = ProductionItem::RepairBuilding(i.bank);
        let order = ProductionOrder {
            item,
            progress: invested,
            fraction: if invested > 0 { 25 } else { 0 },
            cost: if erased { 29000 } else { 7300 },
        };
        w.edit_city(host, |c| {
            c.repair_plots.push((i.bank, hub));
            if erased {
                c.full_cost_repairs.insert(i.bank.index());
            }
            if queued {
                c.queue = vec![order];
            } else {
                c.suspended.push(order);
            }
        });
        let unit = recruit(&mut w, "giovanni_de_medici", 310, false);
        w.move_unit(unit, hub);
        let rt = SimRuntime::rebuild(w.state());
        let player = w.state().players().get(A).unwrap();
        let (culture, built) = (player.culture_overflow, player.buildings_constructed);
        let gold = economy::city_yields(r, w.state(), host).gold;
        gp::actions::prepare(i, r, w.state(), &rt, A, unit)
            .unwrap()
            .apply(r, i, &mut w, &rt, A, &mut vec![]);
        let s = w.state();
        let c = s.cities().get(host).unwrap();
        assert!(!c.has_operating_building(i.bank));
        assert_eq!(economy::city_yields(r, s, host).gold, gold);
        assert_eq!(crate::progression::works::slots(r, c, i.bank), 2);
        assert_eq!(c.building_eras, [(i.bank, c6_rules::Era::Renaissance)]);
        assert!(c.repair_plots.is_empty() && c.queue.is_empty());
        let player = s.players().get(A).unwrap();
        assert_eq!(player.buildings_constructed, built + 1);
        assert_eq!(player.culture_overflow - culture, 2900);
        let balance = if queued {
            (invested + if erased { 0 } else { 21700 }, order.fraction)
        } else {
            (0, 0)
        };
        assert_eq!((c.production_overflow, c.overflow_fraction), balance);
        assert_eq!(c.suspended.contains(&order), !queued);
        assert_eq!(
            economy::city_production_cost_hundredths(r, s, c, item),
            if queued { 29000 } else { 7300 }
        );
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_medici_bank_and_market() {
    use crate::progression::works;
    use c6_state::works::Venue;
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    continents_228(&mut state);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let row = &d["cities"][7];
    let counts = &report(&d, row)["BuildingsConstructed"];
    assert_eq!((num(&counts["147"]), num(&counts["148"])), (1, 3));
    let gold = &report(&d, row)["Gold"];
    assert_eq!(
        ["146", "147", "148", "151", "152", "153"].map(|t| num(&gold[t])),
        [7, 6, 40, 40, 36, 40]
    );
    assert_eq!(
        d["mogadishu_contest"],
        serde_json::json!([
            [146, 7],
            [146, 7],
            [147, 0],
            [147, 0],
            [151, 7],
            [151, 7],
            [152, 0],
            [152, 0]
        ])
    );
    for city in [&d["cities"][0], &d["cities"][4], row] {
        w.set_turn(num(&city["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&city["plot"])),
            String::new(),
        );
    }
    let host = w.state().city_at_plot(PlotId::new(3586)).unwrap().0;
    let site = PlotId::new(num(&row["districts"][0]["plot"]));
    assert_eq!(site, PlotId::new(3668));
    w.transfer_territory(host, site);
    complete_site(&mut w, host, site, DistrictRole::CommercialHub);
    economy::create_building(r, &mut w, host, i.monument);
    let g = &d["recruitment"][7];
    assert_eq!(g["turn"], 145);
    w.set_turn(num(&g["turn"]));
    let unit = recruit(
        &mut w,
        g["person"].as_str().unwrap(),
        num(&g["cost"]) as i32,
        false,
    );
    // Supply arrival and activation to test the recorded pair of completions.
    w.set_turn(147);
    w.set_world_era(c6_rules::Era::Renaissance);
    w.move_unit(unit, site);
    let rt = SimRuntime::rebuild(w.state());
    let cap = trade::trade_capacity(r, w.state(), A);
    gp::actions::prepare(i, r, w.state(), &rt, A, unit)
        .unwrap()
        .apply(r, i, &mut w, &rt, A, &mut vec![]);
    let c = w.state().cities().get(host).unwrap();
    assert_eq!(c.building_plot(i.bank), Some(site));
    assert_eq!(
        c.building_eras.iter().map(|v| v.0).collect::<Vec<_>>(),
        [i.bank, i.market]
    );
    assert_eq!(trade::trade_capacity(r, w.state(), A), cap + 1);
    assert_eq!(works::slots(r, c, i.bank), 2);
    // Isolate the trade thresholds with neutral happiness and no
    // itinerary. Final token counts are a control, not a T147 estimate.
    w.edit_city(host, |c| c.luxury_amenities = 1);
    let output = |s: &GameState| {
        [i.market, i.bank].map(|k| economy::building_output(r, s, host, k).unwrap().gold)
    };
    assert_eq!(output(w.state()), [200, 500]);
    let mut trade_states = Vec::new();
    for (index, kind) in [
        (0, c6_rules::CityState::BandarBrunei),
        (3, c6_rules::CityState::Muscat),
        (11, c6_rules::CityState::Mogadishu),
    ] {
        let minor = add_seat(&mut w, PlayerKind::CityState);
        w.player_mut(minor).unwrap().set_city_state(Some(kind));
        w.set_met(A, minor);
        w.add_envoys(A, minor, num(&d["envoys"][index][0]) as _);
        trade_states.push(minor);
    }
    assert_eq!(output(w.state()), [800, 1700]);
    let taxes = r
        .policies
        .iter()
        .find(|p| p.key == "colonial_taxes")
        .unwrap()
        .kind;
    w.player_mut(A).unwrap().active_policies_mut().push(taxes);
    assert_eq!(output(w.state()), [1000, 2125]);
    let kilwa = w.state().city_at_plot(PlotId::new(2578)).unwrap().0;
    w.complete_wonder(r.suzerainty_wonder.unwrap(), kilwa, PlotId::new(2580));
    // Keep Muscat tied. Vary only the lead at Mogadishu.
    let rival = PlayerId::new(7);
    w.add_envoys(rival, trade_states[1], 3);
    w.add_envoys(rival, trade_states[2], 14);
    assert_eq!(output(w.state()), [1000, 2125]);
    w.remove_envoys(rival, trade_states[2], 1);
    assert_eq!(output(w.state()), [1119, 2379]);
    for key in &row["venue_order"].as_array().unwrap()[1..] {
        let kind = r.buildings.iter().find(|b| key == &b.key).unwrap().kind;
        economy::create_building(r, &mut w, host, kind);
    }
    let c = w.state().cities().get(host).unwrap();
    let slots = works::city_slots(r, w.state(), c).collect::<Vec<_>>();
    let mut all = Vec::new();
    for key in row["venue_order"].as_array().unwrap() {
        let kind = r.buildings.iter().find(|b| key == &b.key).unwrap().kind;
        for index in 0..row["collections"][key.as_str().unwrap()]
            .as_array()
            .unwrap()
            .len()
        {
            all.push((Venue::Building(kind), index as u8));
        }
    }
    assert_eq!(
        slots.iter().map(|s| (s.venue, s.index)).collect::<Vec<_>>(),
        all
    );
}

#[path = "recruitment.rs"]
mod recruitment;
