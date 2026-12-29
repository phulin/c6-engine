//! Chicago's first naval unit and the two American trade grants.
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
