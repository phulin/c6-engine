use super::*;
use crate::lifecycle::apply_found_city;
use crate::state::Board;
use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind};
use c6_rules::{CityState::Akkad, Difficulty::*, FoundingGrants, GameSpeed, Terrain, stock_rules};

const A: PlayerId = PlayerId::new(0);
fn at(x: u32, y: u32) -> PlotId {
    PlotId::new(y * 12 + x)
}

fn field(speed: GameSpeed) -> GameState {
    GameState::new(
        Board::new(12, 10, true, Terrain::Grassland),
        crate::GameSettings {
            seed: 17,
            map_seed: 19,
            turn_limit: 100,
            speed,
            ..Default::default()
        },
    )
}

#[test]
fn ancient_opening_handicaps_and_city_state_walls() {
    let r = stock_rules();
    for (difficulty, major, builders, settlers, minor, walls) in [
        (Settler, 1, 0, 0, 2, false),
        (Chieftain, 1, 0, 0, 2, false),
        (Warlord, 1, 0, 0, 2, false),
        (Prince, 1, 0, 0, 2, false),
        (King, 2, 1, 0, 2, false),
        (Emperor, 3, 1, 1, 3, false),
        (Immortal, 4, 2, 1, 4, true),
        (Deity, 5, 2, 2, 5, true),
    ] {
        let mut state = field(GameSpeed::Standard);
        let rng = *state.rng();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let starts = [at(0, 4), at(6, 4)];
        participants(
            &mut w,
            Roster {
                difficulty,
                major_players: 1,
                ..Default::default()
            },
            &[Akkad],
            &starts,
        );
        assert_eq!(*w.state().rng(), rng);
        let mut minority = None;
        for (id, p) in w.state().players().iter() {
            let start = starts[id.index()];
            assert_eq!(p.gold, 1000);
            assert_eq!(p.faith, 0);
            assert_eq!(p.current_civic, Some(CivicKind::CodeOfLaws));
            assert!(!p.has_civic(CivicKind::CodeOfLaws));
            assert_eq!(p.difficulty(), Some(difficulty));
            let n = if id == A {
                assert_eq!(
                    p.founding_grants,
                    FoundingGrants {
                        builders,
                        settlers,
                        ..Default::default()
                    }
                );
                assert_eq!(p.highest_melee_strength, 20);
                major
            } else {
                assert_eq!(p.highest_melee_strength, 25);
                assert_eq!(p.founding_grants, FoundingGrants::default());
                minority = Some((id, p.units[0], start));
                minor
            };
            assert_eq!(p.units.len(), n + 1);
            let x = if id == A { 0 } else { 6 };
            let left = (x + 11) % 12;
            let expected = [
                start,
                at(left, 4),
                at(left, 5),
                at(left, 3),
                at(x, 5),
                at(x, 3),
            ];
            for (index, &uid) in p.units.iter().enumerate() {
                let u = w.state().units().get(uid).unwrap();
                assert_eq!(u.plot, expected[index]);
                assert_eq!(
                    u.kind,
                    if index == 0 {
                        UnitKind::Settler
                    } else {
                        UnitKind::Warrior
                    }
                );
                assert!(!u.has_moved && u.movement == u.movement_start);
            }
        }
        let (id, unit, plot) = minority.unwrap();
        let city = apply_found_city(&mut w, id, unit, plot, "Akkad".into());
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.has_building(BuildingKind::AncientWalls), walls);
        let minor = w.state().players().get(id).unwrap();
        assert_eq!(
            minor.tech_boosts.contains(TechKind::Engineering.index()),
            walls
        );
        assert_eq!(
            minor.tech_progress[TechKind::Engineering.index()],
            if walls { 9500 } else { 0 }
        );
        assert_eq!(
            c.outer_hp,
            if walls {
                r.building(BuildingKind::AncientWalls).outer_defense_hp as i16
            } else {
                0
            }
        );
    }
}

#[test]
fn forced_alternate_respects_the_search_radius_and_does_not_cross_unrevealed_fog() {
    let start = at(4, 4);
    let other = at(2, 4);
    for (major, obstacle, expected) in [
        (true, Terrain::Coast, other),
        (false, Terrain::Coast, start),
        (true, Terrain::Mountain, start),
    ] {
        let mut state = field(GameSpeed::Standard);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in 0..120 {
            let p = PlotId::new(i);
            if p != start && p != other {
                w.set_terrain(p, obstacle, false);
            }
        }
        participants(
            &mut w,
            Roster {
                major_players: u8::from(major),
                ..Default::default()
            },
            if major { &[] } else { &[Akkad] },
            &[start],
        );
        let p = w.state().players().get(A).unwrap();
        for uid in &p.units[1..] {
            assert_eq!(w.state().units().get(*uid).unwrap().plot, expected);
        }
    }
}

#[test]
fn starting_gold_scales_before_any_turn_income() {
    for (speed, gold) in GameSpeed::ALL.into_iter().zip([500, 600, 1000, 1500, 3000]) {
        let mut state = field(speed);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        participants(
            &mut w,
            Roster {
                major_players: 1,
                ..Default::default()
            },
            &[Akkad],
            &[at(2, 3), at(8, 3)],
        );
        assert!(w.state().players().iter().all(|(_, p)| p.gold == gold));
    }
}

#[test]
fn agenda_retries_exclusive_pairs_without_removing_slots() {
    use crate::diplomacy::agendas::draw;
    use c6_rules::{Leader, OpeningAgenda::*};
    for (history, excluded, allowed) in [
        (Leader::Trajan, 18, WonderAdvocate),
        (Leader::QinShiHuang, 13, Expansionist),
    ] {
        let mut rolls = [excluded, excluded, 31 - excluded].into_iter();
        let choice = draw(&c6_rules::RandomAgenda::ANCIENT, history, None, |bound| {
            assert_eq!(bound, 20);
            rolls.next().unwrap()
        });
        assert_eq!(choice, Some(allowed));
        assert_eq!(rolls.next(), None);
        let mut attempts = 0;
        let fallback = draw(&c6_rules::RandomAgenda::ANCIENT, history, None, |_| {
            attempts += 1;
            excluded
        });
        assert_eq!((fallback, attempts), (Some(CityStateProtector), 5));
    }
}

#[test]
fn working_and_harvesting_wheat_preserves_desert_floodplain_food() {
    use crate::economy::{
        self,
        actions::{self, BuilderAction},
    };
    use c6_rules::Feature;
    let mut state = field(GameSpeed::Standard);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = at(2, 3);
    let p = at(3, 3);
    participants(
        &mut w,
        Roster {
            major_players: 1,
            ..Default::default()
        },
        &[],
        &[home],
    );
    w.set_terrain(p, Terrain::Desert, false);
    w.set_feature(p, Feature::Floodplains);
    w.set_resource(p, c6_core::ResourceKind::Wheat);
    let settler = w.state().players().get(A).unwrap().units[0];
    let city = apply_found_city(&mut w, A, settler, home, "Rome".into());
    economy::reassign_citizens(&mut w, city);
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&p)
    );
    let food = |w: &WorldMut<'_>| economy::plot_yields(w.state(), p, Some(A)).food;
    assert_eq!(food(&w), 300);
    let with_plain = economy::city_yields(w.state(), city).food;
    w.set_feature(p, Feature::None);
    assert_eq!(with_plain - economy::city_yields(w.state(), city).food, 200);
    w.set_feature(p, Feature::Floodplains);
    w.grant_tech(A, TechKind::Pottery);
    let builder = spawn_unit(&mut w, A, UnitKind::Builder, p, None);
    let plan =
        actions::prepare_builder_action(w.state(), A, builder, BuilderAction::HarvestResource)
            .unwrap();
    actions::apply_builder_action(&mut w, A, plan);
    assert_eq!(w.state().board().resource(p), None);
    assert_eq!(w.state().board().feature(p), Feature::Floodplains);
    assert_eq!(food(&w), 200);
    for (t, expected) in [(Terrain::Grassland, 200), (Terrain::Plains, 100)] {
        w.set_terrain(p, t, false);
        assert_eq!(food(&w), expected);
    }
}

mod gaul;

#[test]
fn automatic_city_names_use_leader_capitals_and_reserve_supplied_keys() {
    let mut state = field(GameSpeed::Standard);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    participants(
        &mut w,
        Roster {
            leaders: &[Leader::Gorgo],
            major_players: 1,
            ..Default::default()
        },
        &[Akkad],
        &[at(0, 4), at(6, 4)],
    );
    let rng = c6_core::StockRng::from_seed(0);
    w.set_gameplay_rng(rng);
    assert_eq!(w.founding_name(A, String::new()), "LOC_CITY_NAME_SPARTA");
    let supplied = "LOC_CITY_NAME_ATHENS";
    assert_eq!(w.founding_name(A, supplied.into()), supplied);
    assert_eq!(w.state().rng().gameplay, rng);
    // The reserved capital cannot be reused. Seed zero selects the first remaining name.
    assert_eq!(w.founding_name(A, String::new()), "LOC_CITY_NAME_CORINTH");
    assert_eq!(w.state().rng().gameplay.call_count(), 1);
    let minor = PlayerId::new(1);
    assert_eq!(w.founding_name(minor, String::new()), "LOC_CITY_NAME_AKKAD");
    assert_eq!(
        w.founding_name(minor, String::new()),
        "LOC_CITY_NAME_WASHINGTON"
    );
    assert_eq!(w.state().rng().gameplay.call_count(), 1);
}
