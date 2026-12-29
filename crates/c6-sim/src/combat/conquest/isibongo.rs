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

/// The T175 site and army buildings are from the two city histories.
/// Only the Encampment line and the Oracle are supplied. The unit,
/// condition of the sites and alternate recipients are controlled inputs.
#[test]
fn captured_oracle_grants_general_points_even_without_base_points() {
    use crate::{economy, progression::great_people::settle_great_people};
    use c6_rules::GreatPersonClass as G;
    use c6_state::ProductionItem;
    let (r, ids) = stock_rules();
    let center = PlotId::new(1235);
    let camp = PlotId::new(1307);
    let oracle = PlotId::new(1161);
    for (leader, base) in [(Leader::Shaka, 1), (Leader::LadyTrieu, 0)] {
        let board = Board::new(74, 46, true, Terrain::Grassland);
        let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let [owner, defender] = [0, 1].map(|_| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                74 * 46,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ))
        });
        let recipient = r.leader(Some(leader)).unwrap();
        traits::initialize(r, &mut w, owner, recipient);
        let settler = world::spawn_unit(r, &mut w, defender, ids.settler, center, None);
        let city =
            lifecycle::apply_found_city(r, ids, &mut w, defender, settler, center, String::new());
        w.set_turn(175);
        w.edit_city(city, |c| c.population = 13);
        w.claim_plot_for_city(city, camp);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District {
                kind: ids.encampment,
                plot: camp,
            },
        );
        for key in ["barracks", "armory", "military_academy"] {
            let k = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
            economy::create_building(r, &mut w, city, k);
        }
        let capacity = |s: &GameState, player| {
            economy::stockpile::capacity(r, s, s.players().get(player).unwrap())
        };
        assert_eq!([owner, defender].map(|p| capacity(w.state(), p)), [50, 80]);
        w.complete_wonder(ids.oracle, city, oracle);
        w.set_war(owner, defender, true);
        let unit = world::spawn_unit(r, &mut w, owner, ids.warrior, PlotId::new(1236), None);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(super::take_city(r, &mut w, &rt, unit, city), Some(city));
        let c = w.state().cities().get(city).unwrap();
        assert_eq!((c.owner, c.population), (owner, 9));
        let district = w.state().board().district(camp).unwrap();
        assert_eq!(
            w.state().districts().get(district).unwrap().kind,
            recipient.district(ids.encampment)
        );
        let points = |w: &mut c6_state::WorldMut<'_>| {
            settle_great_people(r, ids, w, owner);
            w.state().players().get(owner).unwrap().gp_earned[G::General as usize]
        };
        assert_eq!([owner, defender].map(|p| capacity(w.state(), p)), [80, 50]);
        // Controlled damage and repair after transfer. The v10 records
        // establish only the operating state at submission.
        let academy = r
            .buildings
            .iter()
            .find(|b| b.key == "military_academy")
            .unwrap()
            .kind;
        w.pillage_building(city, academy);
        assert_eq!(capacity(w.state(), owner), 70);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::RepairBuilding(academy),
        );
        assert_eq!(capacity(w.state(), owner), 80);
        // Each of the three operating buildings contributes one point.
        assert_eq!(points(&mut w), (3 + base + 2) * 100);
        economy::wonders::set_damage(r, &mut w, oracle, true);
        assert_eq!(points(&mut w), (3 + base) * 100);
        economy::wonders::set_damage(r, &mut w, oracle, false);
        w.damage_district(r, district);
        assert_eq!(points(&mut w), 300);
    }
}

/// GOTM 222, seat 3's T175 capital and a subset of nearby city samples.
/// The pressure modifiers are controlled inputs. The save supplies no
/// dominance, emergency history or itemized building damage.
#[test]
fn captured_capital_pressure_and_surviving_buildings() {
    use crate::{
        diplomacy::loyalty::{captured_identity_pressure_q8, identity_pressure_q8},
        economy,
    };
    use c6_state::{
        ProductionItem,
        congress::{EmergencyKey, EmergencyKind, EmergencyReward, Entrant},
    };
    let (r, ids) = stock_rules();
    let board = Board::new(74, 46, true, Terrain::Grassland);
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, defender] = [0, 1].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            74 * 46,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ))
    });
    traits::initialize(r, &mut w, owner, r.leader(Some(Leader::Shaka)).unwrap());
    let mut found = |player, index, pop| {
        let plot = PlotId::new(index);
        let settler = world::spawn_unit(r, &mut w, player, ids.settler, plot, None);
        let id = lifecycle::apply_found_city(r, ids, &mut w, player, settler, plot, String::new());
        w.edit_city(id, |c| c.population = pop);
        id
    };
    found(owner, 1578, 14);
    found(owner, 1084, 5);
    let city = found(defender, 1235, 13);
    found(defender, 1454, 8);
    found(defender, 1680, 10);
    found(defender, 864, 11);
    w.set_turn(175);
    w.set_met(owner, defender);
    w.set_war(owner, defender, true);
    for (kind, site) in [
        (ids.encampment, 1307),
        (ids.holy_site, 1383),
        (ids.campus, 1163),
        (ids.theater_square, 1087),
    ] {
        let plot = PlotId::new(site);
        w.claim_plot_for_city(city, plot);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District { kind, plot },
        );
    }
    for key in [
        "monument",
        "shrine",
        "barracks",
        "water_mill",
        "temple",
        "meeting_house",
        "library",
        "armory",
        "amphitheater",
        "museum_art",
        "medieval_walls",
        "ancient_walls",
        "university",
        "military_academy",
        "renaissance_walls",
    ] {
        let k = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
        economy::create_building(r, &mut w, city, k);
    }
    let preview =
        |s: &GameState| captured_identity_pressure_q8(r, s, s.cities().get(city).unwrap(), owner);
    // The old capital contributes 26 citizens to the hypothetical owner.
    // Plot 1084 adds 5 * 153 ticks against 3652 foreign ticks. Dominance
    // raises just that source to 956 ticks while the plot is still foreign.
    assert_eq!(preview(w.state()), 2640);
    w.player_mut(owner)
        .unwrap()
        .tourism_mut()
        .dominant_over
        .insert(defender.index());
    assert_eq!(preview(w.state()), 2760);
    let unit = world::spawn_unit(r, &mut w, owner, ids.warrior, PlotId::new(1236), None);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(super::take_city(r, &mut w, &rt, unit, city), Some(city));
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.population, c.loyalty_q8()), (9, 50 * 256));
    assert_eq!(c.buildings.iter_ones().count(), 12);
    assert_eq!(c.pillaged_buildings.iter_ones().count(), 2);
    for k in [ids.monument, ids.water_mill] {
        assert!(c.has_building(k) && !c.has_operating_building(k));
    }
    for k in [
        ids.palace,
        ids.ancient_walls,
        ids.medieval_walls,
        ids.renaissance_walls,
    ] {
        assert!(!c.has_building(k));
    }

    // Defeat in a nuclear emergency leaves both nearby Dark Age Zulu
    // cities with negative strength. The distant capital is out of range.
    w.player_mut(owner).unwrap().ages_mut().age = c6_rules::Age::Dark;
    w.edit_congress(|g| {
        g.emergency_rewards.push(EmergencyReward {
            key: EmergencyKey {
                kind: EmergencyKind::Nuclear,
                target: defender,
            },
            members: vec![Entrant {
                player: owner,
                score: 1,
            }],
            success: false,
        })
    });
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(identity_pressure_q8(r, w.state(), c), -20 * 256);
}
