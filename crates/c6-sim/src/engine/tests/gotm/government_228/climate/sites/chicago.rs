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
        let other = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            81,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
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
            // Library alone, without the unrecorded contemporary envoy split.
            assert_eq!(after[3] - base[3], 2);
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
