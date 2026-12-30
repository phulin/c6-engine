use super::*;
use crate::{
    diplomacy,
    progression::{self, boosts},
};
use c6_core::CivicKind;
use c6_rules::Era;

fn participants() -> (GameState, [PlayerId; 6]) {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let ids = std::array::from_fn(|index| {
        let kind = if index < 2 {
            PlayerKind::Major
        } else {
            PlayerKind::CityState
        };
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            80,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ))
    });
    (s, ids)
}

#[test]
fn major_and_following_minor_attack_one_city_state() {
    let (mut s, [major, _, follower, target, _, _]) = participants();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(58);
    w.set_world_era(Era::Classical);
    w.set_met(major, follower);
    w.set_met(major, target);
    w.add_envoys(major, follower, 3);
    diplomacy::apply_declare_war(&mut w, major, target);
    assert!(s.is_at_war(follower, target));
    for id in [major, follower, target] {
        let p = s.players().get(id).unwrap();
        assert_eq!(
            p.civic_boosts.contains(CivicKind::DefensiveTactics.index()),
            id == target
        );
        assert_eq!(
            p.civic_boosts.contains(CivicKind::Nationalism.index()),
            id == follower
        );
    }
}

fn minor_progress() -> [i32; 2] {
    let (mut s, [patron, opponent, minor, a, b, c]) = participants();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Industrial);
    w.set_turn(188);
    w.set_met(patron, minor);
    w.add_envoys(patron, minor, 3);
    for other in [a, b] {
        boosts::met(&mut w, minor, other);
    }
    assert!(
        !w.state()
            .players()
            .get(minor)
            .unwrap()
            .civic_boosts
            .contains(CivicKind::PoliticalPhilosophy.index())
    );
    // The last peer contact occurs while following the patron's declaration.
    w.set_met(patron, c);
    diplomacy::apply_declare_war(&mut w, patron, c);
    assert!(w.state().is_at_war(minor, c));
    w.set_met(patron, opponent);
    diplomacy::apply_declare_war(&mut w, patron, opponent);
    assert!(w.state().is_at_war(minor, opponent));
    let p = s.players().get(minor).unwrap();
    assert!(!p.tech_boosts.contains(c6_core::TechKind::Writing.index()));
    assert!(!p.civic_boosts.contains(CivicKind::DefensiveTactics.index()));
    [CivicKind::PoliticalPhilosophy, CivicKind::Nationalism].map(|kind| {
        assert!(p.civic_boosts.contains(kind.index()));
        p.civic_progress[kind.index()]
    })
}

#[test]
fn third_peer_and_repeated_inherited_wars_grant_once() {
    assert_eq!(minor_progress(), [3400, 40200]);
}

#[test]
#[ignore = "requires GOTM 222 ratings, moments and pair"]
fn gotm_222_inspirations() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let data = read("C6_GOTM_222_RATINGS");
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let wars = &data["declarations"];
    let rows = |key: &str, turn: u32| -> Vec<_> {
        wars[key]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v[0] == turn)
            .map(|v| (num(&v[1]), num(&v[2])))
            .collect()
    };
    assert_eq!(rows("TOTALWARSDECLARED", 58), [(5, 1), (9, 1)]);
    assert_eq!(rows("TOTALWARSAGAINSTPLAYER", 58), [(10, 2)]);
    assert!(
        data["civics"][10]["inspired"]
            .as_array()
            .unwrap()
            .contains(&Value::from(11))
    );
    assert!(
        data["civics"][9]["inspired"]
            .as_array()
            .unwrap()
            .contains(&Value::from(29))
    );
    assert!(rows("TOTALCITIESBUILT", 182).contains(&(18, 1)));
    assert!(rows("TOTALWARSDECLARED", 188).contains(&(18, 6)));
    let last = &data["civics"][20];
    assert_eq!(last["inspired"], serde_json::json!([8, 29]));
    for (key, amount) in ["8", "29"].into_iter().zip(minor_progress()) {
        assert_eq!(num(&last["progress_q8"][key]) * 100, amount as u32 * 256);
    }
    let start = &data["opening"]["civics"][0];
    assert_eq!(start["inspired"], serde_json::json!([2]));
    assert_eq!(start["progress_q8"]["2"], 15 * 256);
    let saved = &data["civics"][0];
    assert_eq!(saved["known"].as_array().unwrap().len(), 39);
    assert_eq!(saved["inspired"].as_array().unwrap().len(), 33);
    for (turn, index, boosted) in [
        (50, 8, true),
        (78, 15, false),
        (121, 21, false),
        (168, 29, false),
        (194, 38, true),
        (211, 44, true),
    ] {
        let m = moments
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                m["seat"] == 0
                    && m["turn"] == turn
                    && m["kind"] == "MOMENT_CIVIC_CULTURVATED_IN_ERA_FIRST"
            })
            .unwrap();
        assert_eq!(m["extra"][1][1], index);
        assert_eq!(
            saved["inspired"]
                .as_array()
                .unwrap()
                .contains(&Value::from(index)),
            boosted
        );
    }
    for (turn, count) in [(50, 6), (121, 17), (208, 36)] {
        assert_eq!(pair["turns"][turn]["civics"], count);
        assert_eq!(pair["turns"][turn - 1]["civics"], count - 1);
    }
    let r = stock_rules();
    let (mut s, [actor, ..]) = participants();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    for (key, ticks) in saved["progress_q8"].as_object().unwrap() {
        let d = r
            .civics
            .iter()
            .find(|d| d.collection_index == key.parse::<u16>().unwrap())
            .unwrap();
        assert!(progression::boost_civic(&mut w, actor, d.kind));
        assert_eq!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .civic_progress_precise(d.kind.index()),
            i64::from(num(ticks)) * crate::state::income::TICK
        );
    }
}
