use super::*;
use crate::diplomacy::{neighbors, opinion};
use c6_rules::modifier::opinion::Opinion::{SixSkyDistant, SixSkyNeighbor};

fn scores(s: &GameState, owner: PlayerId, other: PlayerId) -> [i32; 2] {
    [SixSkyNeighbor, SixSkyDistant].map(|k| s.diplomacy().opinion(owner, other, k).value)
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maya_neighbor_centers() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["end"]["turn"], 243);
    let mut s = opening(&pair, Leader::MansaMusa);
    let [mali, observer] = [0, 6].map(PlayerId::new);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    maya(&mut w, observer);
    // Use the first Population sample as evidence of presence. This
    // includes acquisitions and does not identify the founding action.
    let mut centers = vec![];
    for c in pair["city_entities"].as_array().unwrap() {
        let seat = num(&c["owner"]);
        if !matches!(seat, 0 | 6) {
            continue;
        }
        let first = c["Population"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.parse::<u32>().unwrap())
            .min()
            .unwrap();
        let plot = num(&c["plot"]);
        assert_eq!(pair["end"]["plots"][plot as usize]["saved_owner"], seat);
        centers.push((first, seat, plot));
    }
    centers.sort_unstable();
    assert_eq!(centers.len(), 32);
    let mut nearby = vec![];
    for turn in 1..=243 {
        w.set_turn(turn);
        // Two T49 deals bound contact.
        if turn == 49 {
            w.set_met(observer, mali);
        }
        if turn == 59 {
            opinion::start(&mut w, observer);
        }
        for &(_, seat, plot) in centers.iter().filter(|c| c.0 == turn) {
            found(&mut w, PlayerId::new(seat), plot);
        }
        if turn >= 59 {
            assert_eq!(
                scores(w.state(), observer, mali),
                if turn < 152 { [0, 8] } else { [-8, 0] },
                "T{turn}"
            );
        }
        if turn == 152 {
            assert!(neighbors::adjacent(w.state(), observer, mali));
            assert!(!neighbors::adjacent(w.state(), mali, observer));
        }
    }
    let geometry = w.state().board().geometry();
    for &(_, _, a) in centers.iter().filter(|c| c.1 == 6) {
        for &(_, _, b) in centers.iter().filter(|c| c.1 == 0) {
            let distance = geometry.distance(PlotId::new(a), PlotId::new(b));
            if distance <= 10 {
                nearby.push((a, b, distance));
            }
        }
    }
    assert_eq!(
        nearby,
        [
            (2615, 2708, 9),
            (2450, 2708, 7),
            (2450, 2288, 7),
            (2870, 2708, 7),
            (2870, 2288, 10),
            (3207, 2708, 8),
            (3207, 3885, 10)
        ]
    );
    opinion::start(&mut w, mali);
    assert_eq!(scores(w.state(), mali, observer), [0, 0]);
}

#[test]
fn neighbor_requirement_keeps_the_destroy_signal_sample_until_another_pair_city_changes() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(40, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..3 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            240,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    let [owner, other, third] = [0, 1, 2].map(PlayerId::new);
    maya(&mut w, owner);
    found(&mut w, other, 95);
    found(&mut w, owner, 85); // distance 10
    found(&mut w, owner, 106); // distance 11
    assert!(!neighbors::adjacent(w.state(), owner, other));
    let close = found(&mut w, owner, 101);
    assert!(neighbors::adjacent(w.state(), owner, other));
    crate::lifecycle::ownership::remove(&mut w, close);
    assert!(!neighbors::adjacent(w.state(), owner, other));
    w.set_turn(20);
    w.set_met(owner, other);
    w.set_turn(29);
    opinion::start(&mut w, owner);
    assert_eq!(scores(w.state(), owner, other), [0, 0]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    w.set_turn(30);
    opinion::start(&mut w, other);
    assert_eq!(scores(w.state(), owner, other), [0, 0]);
    opinion::start(&mut w, owner);
    assert_eq!(scores(w.state(), owner, other), [-8, 0]);
    found(&mut w, third, 115);
    assert_eq!(scores(w.state(), owner, other), [-8, 0]);
    found(&mut w, other, 118);
    assert_eq!(scores(w.state(), owner, other), [0, 8]);
    let city = found(&mut w, third, 100);
    crate::lifecycle::ownership::transfer(&mut w, city, owner, 100);
    assert_eq!(scores(w.state(), owner, other), [-8, 0]);
}
