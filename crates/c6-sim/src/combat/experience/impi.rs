//! GOTM 222 reports trained types but no combatants. Exercise both recorded
//! anti-cavalry units under identical conditions on a controlled board.
use super::*;
use crate::SimRuntime;
use crate::state::{Board, Player};
use crate::{traits, world};
use c6_core::Direction;
use c6_core::{GovernmentKind, UnitKind};
use c6_rules::{Leader, MilitaryFormation::*, Terrain, stock_rules};

fn check_unit(key: &str, base: i32, flank: i32, xp: u16) {
    let r = stock_rules();
    let kind = r.units.iter().find(|d| d.key == key).unwrap().kind;
    let board = Board::new(10, 8, false, Terrain::Grassland);
    let target = PlotId::new(44);
    let from = board.geometry().neighbor(target, Direction::East).unwrap();
    let adjacent = board
        .geometry()
        .neighbor(target, Direction::NorthEast)
        .unwrap();
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            GovernmentKind::Chiefdom,
        ))
    };
    let owner = player();
    let rival = player();
    traits::initialize(&mut w, owner, r.leader(Some(Leader::Shaka)).unwrap());
    w.set_war(owner, rival, true);
    let unit = world::spawn_unit(&mut w, owner, kind, from, None);
    let enemy = world::spawn_unit(&mut w, rival, UnitKind::Warrior, target, None);
    world::spawn_unit(&mut w, owner, UnitKind::Warrior, adjacent, None);
    let rt = SimRuntime::rebuild(w.state());
    let strength = |s: &GameState, attacking| {
        let (a, b) = if attacking {
            (from, target)
        } else {
            (target, from)
        };
        strength::evaluate_unit_strength(
            crate::World::from_parts(r, s, &rt),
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
    w.player_facts_mut(owner)
        .unwrap()
        .civics
        .insert(r.flanking_civic.unwrap().index());
    for (rank, bonus) in [(Single, 0), (Corps, 15), (Army, 22)] {
        w.edit_unit(unit, |u| u.formation = rank);
        let u = w.state().units().get(unit).unwrap();
        assert_eq!(
            weapon_strength(r, w.state(), u, AttackMode::Melee),
            base + bonus
        );
        assert_eq!(strength(w.state(), true), base + bonus + flank);
        assert_eq!(strength(w.state(), false), base + bonus + 2);
    }
}

#[test]
fn impi_flanking_and_experience_stack_with_shaka_formations() {
    check_unit("zulu_impi", 45, 4, 5);
    check_unit("spearman", 25, 2, 4);
}

#[test]
fn shaka_ratings_feed_militia_garrison_strikes_and_military_power_but_exclude_bombard() {
    use crate::{economy::construction::grant_formation, lifecycle};
    let r = stock_rules();
    let artillery = r.units.iter().find(|u| u.key == "artillery").unwrap().kind;
    for (kind, rank, melee, ranged, bombard) in [
        (UnitKind::Crossbowman, Corps, 45, 55, 0),
        (UnitKind::Crossbowman, Army, 52, 62, 0),
        (artillery, Corps, 75, 0, 90),
        (artillery, Army, 82, 0, 97),
    ] {
        let mut s = GameState::new(
            1,
            1,
            500,
            Board::new(10, 8, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let [owner, rival] = [0, 1].map(|_| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                80,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                GovernmentKind::Chiefdom,
            ))
        });
        traits::initialize(&mut w, owner, r.leader(Some(Leader::Shaka)).unwrap());
        let center = PlotId::new(42);
        let target_plot = PlotId::new(47);
        let city = lifecycle::apply_found_city(&mut w, owner, UnitId::NONE, center, String::new());
        let target =
            lifecycle::apply_found_city(&mut w, rival, UnitId::NONE, target_plot, String::new());
        let unit = grant_formation(&mut w, city, kind, rank).unwrap();
        history::snapshot(&mut w, owner);
        let p = w.state().players().get(owner).unwrap();
        assert_eq!(i32::from(p.highest_melee_strength), melee);
        assert_eq!(p.land_military_strength, melee.max(ranged));
        assert_eq!(i32::from(p.highest_bombard_strength), bombard);
        if ranged > 0 {
            assert_eq!(city_strike_strength(r, w.state(), city), ranged);
        }
        let defense = |s: &GameState| {
            let (rating, bonus) = city_defense_profile(
                crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
                city,
            )
            .unwrap();
            rating - bonus
        };
        assert_eq!(defense(w.state()), melee);
        w.move_unit(unit, PlotId::new(45));
        assert_eq!(defense(w.state()), melee - 10);
        w.set_war(owner, rival, true);
        let encoded = serde_json::to_vec(w.state()).unwrap();
        let mut restored: GameState = serde_json::from_slice(&encoded).unwrap();
        let mut context = crate::SimRuntime::setup();
        let mut w = restored.world_mut(&mut context);
        let u = w.state().units().get(unit).unwrap();
        assert_eq!(weapon_strength(r, w.state(), u, AttackMode::Ranged), ranged);
        assert_eq!(
            weapon_strength(r, w.state(), u, AttackMode::Bombard),
            bombard
        );
        if rank == Corps && ranged > 0 {
            // A Musketman's 55 melee matches the Corps' ranged weapon.
            // A 50-strength weapon would earn an extra point of XP.
            let guard =
                world::spawn_unit(&mut w, rival, UnitKind::Musketman, PlotId::new(48), None);
            let s = w.state();
            assert_eq!(
                versus_unit(
                    r,
                    s,
                    s.units().get(unit).unwrap(),
                    s.units().get(guard).unwrap(),
                    AttackMode::Ranged,
                    true,
                    false
                ),
                3
            );
        }
        let rt = SimRuntime::rebuild(w.state());
        let plan = AttackPlan {
            priority: false,
            defense: Default::default(),
            attacker: unit,
            mode: if bombard > 0 {
                AttackMode::Bombard
            } else {
                AttackMode::Ranged
            },
            target: CombatTarget::City(target),
            target_plot,
        };
        let forecast = forecast_attack(crate::World::from_parts(r, w.state(), &rt), plan);
        let expected = if bombard > 0 { bombard } else { ranged - 17 };
        assert_eq!(forecast.attacker_strength, expected);
        let live = apply_unit_attack(&mut w, plan);
        assert_eq!(live.attacker_strength, expected);
    }
}
