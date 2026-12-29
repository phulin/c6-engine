//! First three extractions. See scripts/gotm/mali_226.py for the joins.
use super::*;
use crate::{
    progression::{archaeology, works},
    world::spawn_unit,
};
use c6_core::{MovementPoints, StockRng};
use c6_rules::Era;
use c6_state::archaeology::{Record, Source};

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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
        let artifact = archaeology::extract(r, &mut w, MALI, unit, site);
        assert_eq!(artifact.kind, kind);
        assert_eq!(
            w.state().players().get(MALI).unwrap().ages.era_score,
            score + 1
        );
        let excavator = w.state().units().get(unit).unwrap();
        assert!(excavator.movement.is_zero() && excavator.has_moved);
        assert!(archaeology::choices(w.state(), MALI).any(|p| p == origin));
        let placed = archaeology::choose(r, &mut w, MALI, origin).unwrap();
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
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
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
        archaeology::extract(r, &mut w, MALI, unit, site);
        let saved = w.state().units().get(guard).unwrap();
        assert_eq!((saved.movement, saved.has_moved), (before, !spent));
        assert_eq!(w.state().units().get(unit).unwrap().has_moved, !spent);
        archaeology::choose(r, &mut w, MALI, MALI).unwrap();
        assert!(w.state().units().get(unit).unwrap().escort.is_some());
    }
}
