//! Isolate the post-combat handoff. A save pair identifies the acquired
//! city and its population, but does not identify the attacker or its civics.
use crate::{SimRuntime, diplomacy::loyalty::loyalty_per_turn, lifecycle, traits, world};
use c6_core::{Direction, PlayerId, PlotId};
use c6_rules::{
    Feature, Leader,
    MilitaryFormation::{self, *},
    Terrain, stock_rules,
};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind};

struct Site {
    width: u16,
    height: u16,
    wrap: bool,
    plot: PlotId,
    turn: u32,
}

impl Site {
    fn capture(
        &self,
        leader: Leader,
        unlocks: usize,
        rank: MilitaryFormation,
    ) -> (MilitaryFormation, i16, u16) {
        let (r, ids) = stock_rules();
        let board = Board::new(self.width, self.height, self.wrap, Terrain::Grassland);
        let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let mut player = || {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                usize::from(self.width) * usize::from(self.height),
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ))
        };
        let owner = player();
        let defender = player();
        traits::initialize(r, &mut w, owner, r.leader(Some(leader)).unwrap());
        w.set_feature(self.plot, Feature::Floodplains);
        let settler = world::spawn_unit(r, &mut w, defender, ids.settler, self.plot, None);
        let city = lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            defender,
            settler,
            self.plot,
            String::new(),
        );
        w.set_turn(self.turn);
        w.edit_city(city, |c| c.population = 7);
        w.set_war(owner, defender, true);
        for key in ["mercenaries", "nationalism"].into_iter().take(unlocks) {
            let k = r.civics.iter().find(|d| d.key == key).unwrap().kind;
            w.player_mut(owner).unwrap().insert_civic(k);
        }
        let from = w
            .state()
            .board()
            .geometry()
            .neighbor(self.plot, Direction::East)
            .unwrap();
        let unit = world::spawn_unit(r, &mut w, owner, ids.warrior, from, None);
        w.edit_unit(unit, |u| u.formation = rank);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(super::take_city(r, &mut w, &rt, unit, city), Some(city));
        let formed = w.state().units().get(unit).unwrap().formation;
        w.move_unit(unit, self.plot);
        let rt = SimRuntime::rebuild(w.state());
        let loyalty = loyalty_per_turn(r, w.state(), &rt, city);
        w.edit_unit(unit, |u| u.formation = Single);
        let single = loyalty_per_turn(r, w.state(), &rt, city);
        (
            formed,
            loyalty - single,
            w.state().cities().get(city).unwrap().population,
        )
    }
}

#[test]
fn conquest_advances_once_if_unlocked_and_formed_garrison_adds_two() {
    let site = Site {
        width: 10,
        height: 8,
        wrap: false,
        plot: PlotId::new(45),
        turn: 150,
    };
    for (leader, unlocks, rank, expected, extra) in [
        (Leader::Shaka, 0, Single, Single, 0),
        (Leader::Shaka, 1, Corps, Corps, 2),
        (Leader::Shaka, 2, Single, Corps, 2),
        (Leader::Shaka, 2, Corps, Army, 2),
        (Leader::Shaka, 2, Army, Army, 2),
        (Leader::Trajan, 2, Single, Single, 0),
        (Leader::Trajan, 2, Corps, Corps, 0),
    ] {
        assert_eq!(site.capture(leader, unlocks, rank), (expected, extra, 5));
    }
}

#[test]
#[ignore = "requires scripts/gotm/extract.py output for 776661 and 777255"]
fn gotm_222_first_conquest() {
    let data: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(data["seat"]["leader"], "LEADER_SHAKA");
    let turn = data["conquests"]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.parse::<u32>().unwrap())
        .min()
        .unwrap();
    assert_eq!(turn, 167);
    assert_eq!(data["conquests"][turn.to_string()], 1);
    let cities: Vec<_> = data["cities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["founded"].is_null() && c["appeared"] == turn)
        .collect();
    let [city] = cities[..] else {
        panic!("ambiguous capture")
    };
    let plot = city["plot"].as_u64().unwrap() as usize;
    let start = &data["start"];
    assert_eq!(start["plots"][plot]["t"], "TERRAIN_GRASS");
    assert_eq!(start["plots"][plot]["f"], "FEATURE_FLOODPLAINS_GRASSLAND");
    let site = Site {
        width: start["width"].as_u64().unwrap() as _,
        height: start["height"].as_u64().unwrap() as _,
        wrap: start["wrap"].as_bool().unwrap(),
        plot: PlotId::new(plot as _),
        turn,
    };
    let result = site.capture(Leader::Shaka, 1, Single);
    eprintln!("T{turn} plot {plot} (rank, extra loyalty, population) {result:?}");
    assert_eq!(city["population"][(turn + 1).to_string()], result.2);
    assert_eq!(result, (Corps, 2, 5));
}
