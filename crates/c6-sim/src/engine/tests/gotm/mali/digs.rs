//! First three extractions. See scripts/gotm/mali_226.py for the joins.
use super::*;
use crate::state::archaeology::{Record, Source};
use crate::{
    progression::{archaeology, works},
    world::spawn_unit,
};
use c6_core::{MovementPoints, StockRng};
use c6_rules::Era;

const MALI: PlayerId = PlayerId::new(0);

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_first_mali_excavations() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, _) = stock_rules();
    let def = r.archaeology.unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = shows::found(&mut w, MALI, 2896);
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2896)
        .unwrap();
    assert_eq!(row["BuildingsBuiltByType"]["BUILDING_MUSEUM_ARTIFACT"], 1);
    assert_eq!(pair["start"]["plots"][3234]["im"], "IMPROVEMENT_GOODY_HUT");
    w.add_city_building(city, def.museum);
    w.player_mut(MALI).unwrap().insert_civic(def.history);
    let unit = spawn_unit(r, &mut w, MALI, def.archaeologist, PlotId::new(3234), None);
    archaeology::assign(r, &mut w, city, def.archaeologist, unit);
    // Supply independent draws 2/5, 1/4 and 2/3 among least-used works.
    // The observed indices constrain the choices, not the actual RNG seed.
    *w.gameplay_rng() = StockRng::from_seed(10);
    let barb = PlayerId::new(63);
    for (turn, q, kind, origin) in [
        (177, 3234, 2, MALI),
        (178, 3319, 1, MALI),
        (180, 3398, 4, barb),
    ] {
        let plot = PlotId::new(q);
        let village = q == 3234;
        let site = Record {
            plot,
            source: if village {
                Source::Village
            } else {
                Source::Battle
            },
            actor: MALI,
            era: Era::Ancient,
            opponent: (!village).then_some((barb, Era::Classical)),
        };
        w.set_turn(turn);
        w.set_resource(plot, def.antiquity);
        w.edit_archaeology(|data| data.sites.push(site));
        // Supply arrival and remaining movement. No route or escort is recorded.
        w.move_unit(unit, plot);
        w.edit_unit(unit, |u| {
            u.movement = u.movement_start;
            u.has_moved = false;
        });
        assert_eq!(
            archaeology::extractable(r, w.state(), MALI, unit),
            Some(site)
        );
        let score = w.state().players().get(MALI).unwrap().ages.era_score;
        let artifact = archaeology::extract(r, &mut w, MALI, unit, site, &mut Vec::new());
        assert_eq!(artifact.kind, kind);
        assert_eq!(
            w.state().players().get(MALI).unwrap().ages.era_score,
            score + 1
        );
        let excavator = w.state().units().get(unit).unwrap();
        assert!(excavator.movement.is_zero() && excavator.has_moved);
        assert!(archaeology::choices(w.state(), MALI).any(|p| p == origin));
        let placed = archaeology::choose(r, &mut w, MALI, origin, &mut Vec::new()).unwrap();
        assert_eq!(placed.artifact.unwrap().origin, origin);
        let c = w.state().cities().get(city).unwrap();
        let (y, t) = works::owner_output(r, w.state(), c);
        let change =
            |k: &str| num(&row[k][(turn + 1).to_string()]) as i32 - num(&row[k]["177"]) as i32;
        assert_eq!((y.culture / 100, t), (change("Culture"), change("Tourism")));
    }
    assert!(w.state().units().get(unit).is_none());
    assert!(w.state().archaeology().assignments.is_empty());
}

#[test]
fn excavation_syncs_an_escort_only_when_the_archaeologist_spends_moves() {
    let (r, i) = stock_rules();
    let d = r.archaeology.unwrap();
    for spent in [false, true] {
        let (mut s, city) = synthetic_capital();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let plot = PlotId::new(56);
        let site = Record {
            plot,
            source: Source::Village,
            actor: MALI,
            era: Era::Ancient,
            opponent: None,
        };
        w.add_city_building(city, d.museum);
        w.set_resource(plot, d.antiquity);
        w.edit_archaeology(|a| a.sites.push(site));
        let unit = spawn_unit(r, &mut w, MALI, d.archaeologist, plot, None);
        archaeology::assign(r, &mut w, city, d.archaeologist, unit);
        let guard = spawn_unit(r, &mut w, MALI, i.warrior, plot, None);
        crate::movement::change_escort(r, &mut w, guard, Some(unit));
        if spent {
            w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
        }
        let before = w.state().units().get(guard).unwrap().movement;
        archaeology::extract(r, &mut w, MALI, unit, site, &mut Vec::new());
        let saved = w.state().units().get(guard).unwrap();
        assert_eq!((saved.movement, saved.has_moved), (before, !spent));
        assert_eq!(w.state().units().get(unit).unwrap().has_moved, !spent);
        archaeology::choose(r, &mut w, MALI, MALI, &mut Vec::new()).unwrap();
        assert!(w.state().units().get(unit).unwrap().escort.is_some());
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_museum_exchange_keeps_both_excavators() {
    use crate::state::intelligence::CitizenId;
    use crate::state::works::{Slot, Venue};
    use Era::{Ancient, Classical, Industrial, Medieval, Renaissance};
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, _) = stock_rules();
    let d = r.archaeology.unwrap();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Home assignments, arrivals and rolls are supplied. The names and finds
    // are recorded independently of the final museum slots.
    let [a, b] = [2708, 3476].map(|center| shows::found(&mut w, MALI, center));
    let [first, second] = [(a, 2959, 33), (b, 3221, 30)].map(|(city, plot, name)| {
        w.add_city_building(city, d.museum);
        let unit = spawn_unit(r, &mut w, MALI, d.archaeologist, PlotId::new(plot), None);
        archaeology::assign(r, &mut w, city, d.archaeologist, unit);
        w.edit_archaeology(|data| data.assignments.last_mut().unwrap().citizen = CitizenId(name));
        unit
    });
    // No earlier Medieval or Industrial finds. The previous Ancient finds
    // leave definition zero available, also the first choice in isolation.
    for (unit, turn, q, actor, era, other, target, origin, kind, options, draw) in [
        (first, 182, 2959, 6, Medieval, 63, Medieval, 6, 10, 5, 0),
        (first, 185, 2458, 0, Medieval, 63, Medieval, 0, 13, 4, 2),
        (second, 188, 3221, 0, Ancient, 63, Classical, 63, 0, 5, 0),
        (first, 188, 2798, 2, Industrial, 6, Industrial, 2, 20, 5, 0),
        (second, 192, 4399, 0, Medieval, 63, Renaissance, 0, 14, 3, 2),
        (second, 194, 4318, 0, Medieval, 63, Medieval, 63, 11, 2, 0),
    ] {
        let plot = PlotId::new(q);
        let site = Record {
            plot,
            source: Source::Battle,
            actor: PlayerId::new(actor),
            era,
            opponent: Some((PlayerId::new(other), target)),
        };
        w.set_turn(turn);
        w.move_unit(unit, plot);
        w.set_resource(plot, d.antiquity);
        w.edit_archaeology(|data| data.sites.push(site));
        *w.gameplay_rng() = (0..)
            .map(StockRng::from_seed)
            .find(|rng| (*rng).clone().draw_index(options) == draw)
            .unwrap();
        let find = archaeology::extract(r, &mut w, MALI, unit, site, &mut Vec::new());
        assert_eq!(find.kind, kind);
        assert_eq!(
            w.state()
                .archaeology()
                .excavation(find)
                .unwrap()
                .artifact
                .origin,
            site.actor
        );
        let work =
            archaeology::choose(r, &mut w, MALI, PlayerId::new(origin), &mut Vec::new()).unwrap();
        assert_eq!(
            w.state().archaeology().excavation(find).unwrap().artifact,
            work.artifact.unwrap()
        );
    }
    assert!(w.state().archaeology().assignments.is_empty());
    let before = w.state().archaeology().excavations.clone();
    let venue = Venue::Building(d.museum);
    let last = |city| Slot {
        city,
        venue,
        index: 2,
    };
    let output = |s: &GameState, city| works::owner_output(r, s, s.cities().get(city).unwrap()).1;
    assert_eq!([a, b].map(|city| output(w.state(), city)), [9, 9]);
    // One possible swap of works 75 and 83. Only 2708's final grouping
    // and the change in city Tourism are known, not the transaction date.
    w.set_turn(195);
    let swap = works::Order::Move {
        from: last(a),
        to: last(b),
    };
    works::validate(r, w.state(), MALI, swap).unwrap();
    works::apply(r, &mut w, swap, &mut Vec::new());
    assert_eq!(w.state().archaeology().excavations, before);
    assert_eq!([a, b].map(|city| output(w.state(), city)), [18, 9]);
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2708)
        .unwrap();
    assert_eq!(num(&row["Tourism"]["196"]) - num(&row["Tourism"]["195"]), 9);
    for (city, q, name) in [(a, 4318, 30), (b, 2798, 33)] {
        let c = w.state().cities().get(city).unwrap();
        let work = c.works.iter().find(|work| work.slot == last(city)).unwrap();
        let find = w
            .state()
            .archaeology()
            .excavation(work.artifact.unwrap())
            .unwrap();
        assert_eq!(
            (find.artifact.site.plot, find.citizen),
            (PlotId::new(q), CitizenId(name))
        );
    }
}
