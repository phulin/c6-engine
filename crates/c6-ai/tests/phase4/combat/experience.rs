use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::UnitKind;
use c6_rules::{Alliance, CityState, GreatPersonClass as Class, Leader};
use c6_sim::CombatOrder;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::diplomacy::{Deal, Terms};

fn rivals(w: &mut WorldMut<'_>) {
    if w.state().players().get(A).unwrap().cities.is_empty() {
        found(w, A, 1);
    }
    if w.state().players().get(B).unwrap().cities.is_empty()
        && w.state().players().get(B).unwrap().kind != PlayerKind::Barbarian
    {
        found(w, B, 17);
    }
    w.set_war(A, B, true);
}

fn patron(w: &mut WorldMut<'_>, city: CityState, owner: PlayerId) {
    w.edit_player(C, |player| player.city_state = Some(city));
    w.set_met(owner, C);
    w.add_envoys(owner, C, 3);
}

fn xp(sim: &Simulator, id: UnitId) -> u16 {
    sim.state().units().get(id).unwrap().xp
}

fn shoot(sim: &mut Simulator, id: UnitId, mode: AttackMode) {
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: id,
            plot: plot(8),
            mode,
        }),
    )
    .unwrap();
}

#[test]
fn weapon_ratio_kills_and_formation_strength_feed_both_awards() {
    for (unit, mode, damage, expected) in [
        (UnitKind::Warrior, AttackMode::Melee, false, 4),
        (UnitKind::Warrior, AttackMode::Melee, true, 5),
        (UnitKind::Archer, AttackMode::Ranged, false, 3),
        (UnitKind::Archer, AttackMode::Ranged, true, 4),
        (UnitKind::Catapult, AttackMode::Bombard, false, 3),
    ] {
        let (mut sim, (a, b)) = scenario(&[Major, Major], |w| {
            rivals(w);
            let a = spawn(w, A, unit, 7);
            let b = spawn(w, B, UnitKind::Warrior, 8);
            if damage {
                w.edit_unit(b, |u| u.hp = 1);
            }
            (a, b)
        });
        shoot(&mut sim, a, mode);
        assert_eq!(xp(&sim, a), expected);
        if !damage {
            assert_eq!(xp(&sim, b), 3);
        }
    }
    let (mut sim, (a, b)) = scenario(&[Major, Major], |w| {
        rivals(w);
        let a = spawn(w, A, UnitKind::Archer, 7);
        let b = spawn(w, B, UnitKind::Warrior, 8);
        w.edit_unit(b, |u| u.formation = c6_rules::MilitaryFormation::Corps);
        (a, b)
    });
    shoot(&mut sim, a, AttackMode::Ranged);
    assert_eq!((xp(&sim, a), xp(&sim, b)), (4, 2));
}

#[test]
fn kabul_only_changes_offense_and_combines_additively_with_commander_grants() {
    for (patron_id, tied, expected) in [(A, false, 8), (B, false, 5), (A, true, 5)] {
        let (mut sim, (a, b)) = scenario(&[Major, Major, Minor], |w| {
            rivals(w);
            patron(w, CityState::Kabul, patron_id);
            if tied {
                w.add_envoys(B, C, 3);
            }
            let a = spawn(w, A, UnitKind::Archer, 7);
            w.edit_unit_grants(a, |g| g.experience_percent = 50);
            (a, spawn(w, B, UnitKind::Warrior, 8))
        });
        shoot(&mut sim, a, AttackMode::Ranged);
        assert_eq!((xp(&sim, a), xp(&sim, b)), (expected, 3));
    }
}

#[test]
fn combat_caps_at_eight_then_at_promotion_and_never_gives_barbarians_xp() {
    for (kind, level, start, expected) in [
        (Major, 0, 0, 8),
        (Major, 0, 14, 15),
        (Major, 0, 15, 15),
        (PlayerKind::Barbarian, 1, 15, 16),
        (PlayerKind::FreeCities, 1, 15, 16),
    ] {
        let (mut sim, (a, b)) = scenario(&[Major, kind, Minor], |w| {
            rivals(w);
            patron(w, CityState::Kabul, A);
            let a = spawn(w, A, UnitKind::Warrior, 7);
            w.edit_unit(a, |u| {
                u.level = level;
                u.xp = start;
            });
            w.edit_unit_grants(a, |g| g.experience_percent = 50);
            (a, spawn(w, B, UnitKind::Warrior, 8))
        });
        attack(&mut sim, a, 8);
        assert_eq!(xp(&sim, a), expected);
        assert_eq!(
            xp(&sim, b),
            if kind == PlayerKind::Barbarian { 0 } else { 3 }
        );
    }
}

#[test]
fn district_awards_keep_capture_bonus_and_ignore_defensive_multipliers() {
    let (mut sim, a) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        w.edit_city(city, |c| c.hp = 1);
        rivals(w);
        patron(w, CityState::Kabul, A);
        let a = spawn(w, A, UnitKind::Warrior, 7);
        w.edit_unit(a, |u| {
            u.level = 1;
            u.xp = 15;
        });
        a
    });
    attack(&mut sim, a, 8);
    assert_eq!(xp(&sim, a), 35);
    let (mut sim, (city, target)) = scenario(&[Major, Major, Minor], |w| {
        let city = found(w, A, 6);
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.strikes_remaining = 1;
            c.outer_hp = 100;
        });
        rivals(w);
        let target = spawn(w, B, UnitKind::Warrior, 8);
        w.edit_unit_grants(target, |g| g.experience_percent = 100);
        (city, target)
    });
    sim.execute(
        A,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)),
    )
    .unwrap();
    assert_eq!(xp(&sim, target), 2);
}

#[test]
fn wolin_awards_direct_points_for_military_kills_on_either_side() {
    for (kind, killer, naval, expected) in [
        (Major, A, false, 500),
        (Minor, A, false, 500),
        (Major, B, false, 500),
        (Major, A, true, 700),
        (PlayerKind::Barbarian, A, false, 0),
        (PlayerKind::FreeCities, A, false, 0),
    ] {
        let (mut sim, a) = scenario(&[Major, kind, Minor], |w| {
            rivals(w);
            patron(w, CityState::Wolin, killer);
            if naval {
                for x in [7, 8] {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
            }
            let unit = if naval {
                UnitKind::Galley
            } else {
                UnitKind::Warrior
            };
            let a = spawn(w, A, unit, 7);
            let b = spawn(w, B, unit, 8);
            w.edit_unit(if killer == A { b } else { a }, |u| u.hp = 1);
            a
        });
        attack(&mut sim, a, 8);
        let p = sim.state().players().get(killer).unwrap();
        assert_eq!(
            p.person_points(Class::General),
            if naval { 0 } else { expected }
        );
        assert_eq!(
            p.person_points(Class::Admiral),
            if naval { expected } else { 0 }
        );
    }
}

#[test]
fn gilgamesh_shares_with_one_closest_eligible_ally_inside_five_tiles() {
    for (war, ally, range, expected) in [
        (true, true, 5, 4),
        (true, true, 6, 0),
        (false, true, 5, 0),
        (true, false, 5, 0),
    ] {
        let (mut sim, (a, left, right)) = scenario(&[Major, Major, Major], |w| {
            found(w, C, 22);
            w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Gilgamesh));
            rivals(w);
            if war {
                w.set_war(C, B, true);
            }
            if ally {
                w.add_deal(Deal {
                    from: A,
                    to: C,
                    active: true,
                    expires: 20,
                    terms: Terms {
                        alliance: Some(Alliance::Economic),
                        ..Default::default()
                    },
                });
            }
            let a = spawn(w, A, UnitKind::Warrior, 7);
            spawn(w, B, UnitKind::Warrior, 8);
            let locked = spawn(w, C, UnitKind::Warrior, 10);
            w.edit_unit(locked, |u| u.xp = 15);
            spawn(w, C, UnitKind::Builder, 11);
            let left = spawn(w, C, UnitKind::Warrior, 8 - range);
            let right = spawn(w, C, UnitKind::Warrior, 8 + range);
            (a, left, right)
        });
        attack(&mut sim, a, 8);
        assert_eq!((xp(&sim, left), xp(&sim, right)), (expected, 0));
    }
}

#[test]
fn training_and_economic_alliance_share_kabul_only_at_level_three() {
    let partner = PlayerId::new(3);
    for (points, expected) in [(959, 4), (960, 7)] {
        let (mut sim, a) = scenario(&[Major, Major, Minor, Major], |w| {
            rivals(w);
            found(w, partner, 22);
            w.set_met(A, C);
            patron(w, CityState::Kabul, partner);
            w.add_deal(Deal {
                from: A,
                to: partner,
                active: true,
                expires: 30,
                terms: Terms {
                    alliance: Some(Alliance::Economic),
                    ..Default::default()
                },
            });
            w.set_alliance_points(A, partner, points);
            let a = spawn(w, A, UnitKind::Archer, 7);
            w.edit_unit_grants(a, |g| {
                g.training.insert(c6_rules::training::Training::Timur)
            });
            spawn(w, B, UnitKind::Warrior, 8);
            a
        });
        shoot(&mut sim, a, AttackMode::Ranged);
        assert_eq!(xp(&sim, a), expected);
    }
}

#[test]
fn gilgamesh_receives_unclipped_award_from_ally_but_only_for_ranged_city_attacks() {
    for (unit, mode, expected) in [
        (UnitKind::Warrior, AttackMode::Melee, 0),
        (UnitKind::Archer, AttackMode::Ranged, 3),
    ] {
        let (mut sim, (a, recipient)) = scenario(&[Major, Major, Major], |w| {
            found(w, A, 2);
            found(w, B, 8);
            found(w, C, 21);
            w.edit_player_facts(C, |facts| facts.leader = Some(Leader::Gilgamesh));
            w.set_war(A, B, true);
            w.set_war(C, B, true);
            w.add_deal(Deal {
                from: A,
                to: C,
                active: true,
                expires: 20,
                terms: Terms {
                    alliance: Some(Alliance::Economic),
                    ..Default::default()
                },
            });
            let a = spawn(w, A, unit, 7);
            w.edit_unit(a, |u| u.xp = 14);
            (a, spawn(w, C, UnitKind::Warrior, 12))
        });
        shoot(&mut sim, a, mode);
        assert_eq!((xp(&sim, a), xp(&sim, recipient)), (15, expected));
    }
}

#[test]
fn post_combat_grants_truncate_formation_strength_before_speed_scaling() {
    // A warrior army has 37 combat strength. Gorgo earns 18 culture
    // and Wolin 9 commander points before the speed multiplier.
    for (speed, (culture, points)) in
        c6_rules::GameSpeed::ALL
            .into_iter()
            .zip([(9, 4), (12, 6), (18, 9), (27, 13), (54, 27)])
    {
        let (mut sim, a) = scenario_at_speed(&[Major, Major, Minor], speed, |w| {
            rivals(w);
            patron(w, CityState::Wolin, A);
            w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Gorgo));
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(b, |u| {
                u.hp = 1;
                u.formation = c6_rules::MilitaryFormation::Army;
            });
            spawn(w, A, UnitKind::Musketman, 7)
        });
        attack(&mut sim, a, 8);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(
            (p.culture_overflow, p.person_points(Class::General)),
            (culture * 100, points * 100)
        );
    }
}

mod mandekalu;
