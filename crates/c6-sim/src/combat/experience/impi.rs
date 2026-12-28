//! GOTM 222 reports trained types but no combatants. Exercise both recorded
//! anti-cavalry units under identical conditions on a controlled board.
use super::*;
use crate::{traits, world};
use c6_core::Direction;
use c6_rules::{Leader, MilitaryFormation::*, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, Player};

fn check_unit(key: &str, base: i32, flank: i32, xp: u16) {
    let (r, ids) = stock_rules();
    let kind = r.units.iter().find(|d| d.key == key).unwrap().kind;
    let board = Board::new(10, 8, false, Terrain::Grassland);
    let target = PlotId::new(44);
    let from = board.geometry().neighbor(target, Direction::East).unwrap();
    let adjacent = board
        .geometry()
        .neighbor(target, Direction::NorthEast)
        .unwrap();
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut player = || {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            80,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ))
    };
    let owner = player();
    let rival = player();
    traits::initialize(r, &mut w, owner, r.leader(Some(Leader::Shaka)).unwrap());
    w.set_war(owner, rival, true);
    let unit = world::spawn_unit(r, &mut w, owner, kind, from, None);
    let enemy = world::spawn_unit(r, &mut w, rival, ids.warrior, target, None);
    world::spawn_unit(r, &mut w, owner, ids.warrior, adjacent, None);
    let rt = SimRuntime::rebuild(w.state());
    let strength = |s: &GameState, attacking| {
        let (a, b) = if attacking {
            (from, target)
        } else {
            (target, from)
        };
        strength::evaluate_unit_strength(
            r,
            s,
            &rt,
            unit,
            attacking,
            AttackMode::Melee,
            Some(CombatTarget::Unit(enemy)),
            a,
            b,
        )
    };
    let s = w.state();
    assert_eq!(strength(s, true), base);
    assert_eq!(strength(s, false), base);
    let u = s.units().get(unit).unwrap();
    assert_eq!(
        versus_unit(
            r,
            s,
            u,
            s.units().get(enemy).unwrap(),
            AttackMode::Melee,
            true,
            false
        ),
        xp
    );
    assert_eq!(modified(r, s, u, 4, false), xp);
    w.player_mut(owner)
        .unwrap()
        .insert_civic(r.flanking_civic.unwrap());
    for (rank, bonus) in [(Single, 0), (Corps, 15), (Army, 22)] {
        w.edit_unit(unit, |u| u.formation = rank);
        assert_eq!(strength(w.state(), true), base + bonus + flank);
        assert_eq!(strength(w.state(), false), base + bonus + 2);
    }
}

#[test]
fn impi_flanking_and_experience_stack_with_shaka_formations() {
    check_unit("zulu_impi", 45, 4, 5);
    check_unit("spearman", 25, 2, 4);
}
