use super::*;
use crate::lifecycle::apply_found_city;
use c6_rules::{CityState::Akkad, Difficulty::*, FoundingGrants, Terrain, stock_rules};
use c6_state::{Board, DeltaLog};

const A: PlayerId = PlayerId::new(0);
fn at(x: u32, y: u32) -> PlotId {
    PlotId::new(y * 12 + x)
}

fn field(speed: GameSpeed) -> GameState {
    GameState::new_at_speed(
        17,
        19,
        100,
        Board::new(12, 10, true, Terrain::Grassland),
        stock_rules().0.wonders.len(),
        speed,
    )
}

#[test]
fn ancient_opening_handicaps_and_city_state_walls() {
    let (r, ids) = stock_rules();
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
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let starts = [at(0, 4), at(6, 4)];
        participants(
            r,
            ids,
            &mut w,
            StockSetup {
                difficulty,
                ..Default::default()
            },
            1,
            &[Akkad],
            &starts,
        );
        assert_eq!(*w.state().rng(), rng);
        let mut minority = None;
        for (id, p) in w.state().players().iter() {
            let start = starts[id.index()];
            assert_eq!(p.gold, 1000);
            assert_eq!(p.faith, 0);
            assert_eq!(p.current_civic, Some(ids.c_code_of_laws));
            assert!(!p.has_civic(ids.c_code_of_laws));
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
                assert_eq!(u.kind, if index == 0 { ids.settler } else { ids.warrior });
                assert!(!u.has_moved && u.movement == u.movement_start);
            }
        }
        let (id, unit, plot) = minority.unwrap();
        let city = apply_found_city(r, ids, &mut w, id, unit, plot, "Akkad".into());
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.has_building(ids.ancient_walls), walls);
        assert_eq!(
            c.outer_hp,
            if walls {
                r.building(ids.ancient_walls).outer_defense_hp as i16
            } else {
                0
            }
        );
    }
}

#[test]
fn forced_alternate_respects_the_search_radius_and_does_not_cross_unrevealed_fog() {
    let (r, ids) = stock_rules();
    let start = at(4, 4);
    let other = at(2, 4);
    for (major, obstacle, expected) in [
        (true, Terrain::Coast, other),
        (false, Terrain::Coast, start),
        (true, Terrain::Mountain, start),
    ] {
        let mut state = field(GameSpeed::Standard);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for i in 0..120 {
            let p = PlotId::new(i);
            if p != start && p != other {
                w.set_terrain(p, obstacle, false);
            }
        }
        participants(
            r,
            ids,
            &mut w,
            StockSetup::default(),
            u8::from(major),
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
    let (r, ids) = stock_rules();
    for (speed, gold) in GameSpeed::ALL.into_iter().zip([500, 600, 1000, 1500, 3000]) {
        let mut state = field(speed);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        participants(
            r,
            ids,
            &mut w,
            StockSetup {
                speed,
                ..Default::default()
            },
            1,
            &[Akkad],
            &[at(2, 3), at(8, 3)],
        );
        assert!(w.state().players().iter().all(|(_, p)| p.gold == gold));
    }
}

#[test]
fn agenda_retries_exclusive_pairs_without_removing_slots() {
    use c6_rules::{HistoricalAgenda::*, OpeningAgenda::*};
    for (history, excluded, allowed) in [
        (OptimusPrinceps, 18, WonderAdvocate),
        (WonderObsessed, 13, Expansionist),
    ] {
        let mut rolls = [excluded, excluded, 31 - excluded].into_iter();
        let choice = draw_agenda(history, |bound| {
            assert_eq!(bound, 20);
            rolls.next().unwrap()
        });
        assert_eq!(choice, allowed);
        assert_eq!(rolls.next(), None);
        let mut attempts = 0;
        let fallback = draw_agenda(history, |_| {
            attempts += 1;
            excluded
        });
        assert_eq!((fallback, attempts), (CityStateProtector, 5));
    }
}
