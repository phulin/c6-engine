mod hunza;
use super::*;
use crate::{
    lifecycle,
    progression::{grant_civic, grant_technology},
};
use c6_rules::Era::{Industrial, Modern};
use c6_state::WorldMut;

fn add(w: &mut WorldMut<'_>, kind: PlayerKind) -> PlayerId {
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

fn found(w: &mut WorldMut<'_>, owner: PlayerId) {
    let (r, i) = stock_rules();
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    let plot = PlotId::new(34);
    let u = crate::world::spawn_unit(r, w, owner, i.settler, plot, None);
    let city = lifecycle::apply_found_city(r, i, w, owner, u, plot, String::new());
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .has_building(i.ancient_walls)
    );
}

fn field() -> GameState {
    GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        stock_rules().0.wonders.len(),
    )
}

#[test]
fn walls_can_finish_shared_engineering_or_precede_a_later_assignment() {
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Industrial);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    let early = add(&mut w, PlayerKind::CityState);
    for &major in &majors[..3] {
        grant_technology(r, &mut w, major, i.engineering);
    }
    assert_eq!(
        w.state().players().get(early).unwrap().tech_progress[i.engineering.index()],
        15900
    );
    found(&mut w, early);
    let p = w.state().players().get(early).unwrap();
    assert!(p.has_tech(i.engineering));
    assert_eq!(p.tech_progress[i.engineering.index()], 0);
    let late = add(&mut w, PlayerKind::CityState);
    assert_eq!(
        w.state().players().get(late).unwrap().tech_progress[i.engineering.index()],
        0
    );
    // A later qualifying major overwrites the Eureka without clearing it.
    assert!(crate::progression::boost_tech(
        r,
        &mut w,
        late,
        i.engineering
    ));
    grant_technology(r, &mut w, majors[3], i.engineering);
    let p = w.state().players().get(late).unwrap();
    assert!(p.tech_boosts.contains(i.engineering.index()));
    assert_eq!(p.tech_progress[i.engineering.index()], 15900);
    assert!(!p.has_tech(i.engineering));
}

#[test]
#[ignore = "requires the opening and submission GOTM 222 ratings"]
fn gotm_222_late_city_state_research() {
    let data: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_RATINGS").unwrap()).unwrap(),
    )
    .unwrap();
    let boosted = |table: &Value| {
        table["boosted"]
            .as_array()
            .unwrap()
            .contains(&Value::from(18))
    };
    for n in 6..12 {
        assert!(!boosted(&data["opening"]["techs"][n]));
    }
    for n in (6..12).chain(14..21) {
        assert!(boosted(&data["techs"][n]));
    }
    for (n, points) in [(17, 159), (19, 63), (20, 63)] {
        assert_eq!(data["techs"][n]["progress_q8"]["18"], points * 256);
    }
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let majors: [_; 6] = std::array::from_fn(|_| add(&mut w, PlayerKind::Major));
    w.set_world_era(Industrial);
    // Supply prior discoveries. A new player doesn't inherit these balances.
    for &major in &majors {
        grant_technology(r, &mut w, major, i.engineering);
        grant_civic(r, &mut w, major, i.c_political_philosophy);
    }
    w.set_turn(182);
    let minor = add(&mut w, PlayerKind::CityState);
    found(&mut w, minor);
    let p = w.state().players().get(minor).unwrap();
    assert_eq!(p.tech_progress[i.engineering.index()], 6300);
    assert_eq!(p.civic_progress[i.c_political_philosophy.index()], 0);

    // Supply threshold events, not inferred dates or individual research orders.
    for (era, techs, civics) in [
        (
            Industrial,
            &[26, 31, 35, 36, 41][..],
            &[10, 31, 32, 33, 37, 39][..],
        ),
        (Modern, &[42][..], &[38][..]),
    ] {
        w.set_world_era(era);
        for &index in techs {
            let k = r
                .techs
                .iter()
                .find(|d| d.collection_index == index)
                .unwrap()
                .kind;
            for (n, &major) in majors[..3].iter().enumerate() {
                grant_technology(r, &mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["techs"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_tech(k));
                assert_eq!(
                    p.tech_progress_precise(k.index()),
                    i64::from(expected) * c6_state::income::TICK
                );
            }
        }
        for &index in civics {
            let k = r
                .civics
                .iter()
                .find(|d| d.collection_index == index)
                .unwrap()
                .kind;
            for (n, &major) in majors[..3].iter().enumerate() {
                grant_civic(r, &mut w, major, k);
                let expected = if n < 2 {
                    0
                } else {
                    num(&data["civics"][20]["progress_q8"][index.to_string()])
                };
                let p = w.state().players().get(minor).unwrap();
                assert!(!p.has_civic(k));
                assert_eq!(
                    p.civic_progress_precise(k.index()),
                    i64::from(expected) * c6_state::income::TICK
                );
            }
        }
    }
}
