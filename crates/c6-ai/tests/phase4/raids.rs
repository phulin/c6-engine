use super::*;
use c6_core::TribeId;
use c6_rules::{
    Difficulty,
    barbarians::{TribeKind, TribeName},
};
use c6_state::ScoutReport;

const PLAYERS: &[PlayerKind] = &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian];

fn camp(w: &mut WorldMut<'_>, x: u32, scout_x: u32) -> (TribeId, UnitId) {
    let ids = stock_rules().1;
    w.place_camp(plot(x), 1);
    let t = w
        .start_tribe(
            plot(x),
            TribeName {
                kind: TribeKind::Melee,
                number: 1,
            },
        )
        .unwrap();
    let u = spawn(w, C, ids.scout, scout_x);
    w.edit_unit(u, |u| u.tribe = Some(t));
    w.edit_tribe(t, |t| t.scout = u);
    (t, u)
}

#[test]
fn spotting_an_improvement_starts_a_shared_cooldown_without_revealing_the_center() {
    for (difficulty, delay) in [
        (Difficulty::Settler, 18),
        (Difficulty::Prince, 9),
        (Difficulty::Emperor, 3),
        (Difficulty::Immortal, 0),
        (Difficulty::Deity, 0),
    ] {
        let (mut sim, (city, scout, other)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            w.player_mut(A).unwrap().human_difficulty = Some(difficulty);
            let city = found(w, A, 3);
            found(w, A, 15);
            found(w, B, 22);
            w.set_improvement(plot(4), stock_rules().1.farm);
            let (_, scout) = camp(w, 9, 7);
            let (_, other) = camp(w, 19, 12);
            (city, scout, other)
        });
        sim.execute(
            C,
            Command::MoveUnit {
                unit: scout,
                to: plot(6),
            },
        )
        .unwrap();
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_visible(plot(4)));
        assert!(!v.is_visible(plot(3)));
        assert_eq!(sim.state().tribes()[0].report.unwrap().city, city);
        assert_eq!(sim.state().raid_allowed_turn(A), sim.state().turn() + delay);
        sim.execute(
            C,
            Command::MoveUnit {
                unit: other,
                to: plot(13),
            },
        )
        .unwrap();
        assert_eq!(sim.state().tribes()[1].report.is_some(), delay == 0);
    }
}

#[test]
fn sight_needs_a_visibility_transition_and_an_owned_site() {
    for (improved, shared) in [(false, false), (true, true), (true, false)] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            found(w, A, 3);
            found(w, B, 22);
            if improved {
                w.set_improvement(plot(4), stock_rules().1.farm);
            }
            if shared {
                spawn(w, C, stock_rules().1.warrior, 5);
            }
            let (_, u) = camp(w, 11, 7);
            let m = c6_sim::visibility::snapshot_plot_for_player(
                stock_rules().0,
                w.state(),
                C,
                plot(4),
            );
            w.remember_plot(C, plot(4), m);
            u
        });
        assert!(sim.state().tribes()[0].report.is_none());
        sim.execute(
            C,
            Command::MoveUnit {
                unit: scout,
                to: plot(6),
            },
        )
        .unwrap();
        assert_eq!(
            sim.state().tribes()[0].report.is_some(),
            improved && !shared
        );
    }
}

#[test]
fn reporting_scout_keeps_first_city_while_spotting_another_player() {
    let (mut sim, (city, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 10);
        let (t, scout) = camp(w, 15, 7);
        w.edit_tribe(t, |t| {
            t.report = Some(ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Prince,
            })
        });
        (city, scout)
    });
    sim.execute(
        C,
        Command::MoveUnit {
            unit: scout,
            to: plot(8),
        },
    )
    .unwrap();
    assert_eq!(sim.state().tribes()[0].report.unwrap().city, city);
    assert_eq!(sim.state().raid_allowed_turn(B), sim.state().turn() + 9);
}

#[test]
fn recruitment_requires_boldness_available_tags_and_distinct_units() {
    let ids = stock_rules().1;
    let (mut sim, (t, units)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        let (t, _) = camp(w, 11, 12);
        w.edit_tribe(t, |t| {
            t.boldness = 9;
            t.delivered.push(ScoutReport {
                city,
                plot: plot(3),
                owner: A,
                difficulty: Difficulty::Prince,
            });
        });
        let units = [
            (ids.warrior, 70),
            (ids.warrior, 40),
            (ids.warrior, 90),
            (ids.spearman, 100),
            (ids.archer, 100),
        ]
        .map(|(kind, hp)| {
            let u = spawn(w, C, kind, 11);
            w.edit_unit(u, |u| {
                u.hp = hp;
                u.tribe = Some(t);
            });
            u
        });
        (t, units)
    });
    let request = |recruits| Command::MusterRaid { tribe: t, recruits };
    assert!(sim.validate(C, &request(vec![])).is_err());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .edit_tribe(t, |t| t.boldness = 10);
    sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let before = sim.snapshot();
    for recruits in [
        vec![units[0], units[0]],
        vec![units[3]],
        vec![units[0], units[1], units[2]],
        vec![UnitId::NONE],
    ] {
        assert!(sim.execute(C, request(recruits)).is_err());
        assert!(sim.state() == &before);
    }
    let command = request(vec![units[2], units[1], units[4]]);
    sim.execute(C, command).unwrap();
    assert!(sim.validate(C, &request(vec![])).is_err());
}

#[test]
fn target_transfer_cancels_sightings_deliveries_and_musters_but_keeps_other_targets() {
    let (sim, (first, second)) = scenario(PLAYERS, |w| {
        let first = found(w, A, 3);
        let second = found(w, B, 21);
        let (id, _) = camp(w, 11, 12);
        let target = ScoutReport {
            city: first,
            owner: A,
            plot: plot(3),
            difficulty: Difficulty::Prince,
        };
        let other = ScoutReport {
            city: second,
            owner: B,
            plot: plot(21),
            difficulty: Difficulty::Prince,
        };
        w.edit_tribe(id, |t| {
            t.report = Some(target);
            t.delivered.extend([target, other, target]);
            t.muster = Some(c6_state::Muster { target, started: 1 });
        });
        (first, second)
    });
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    s.world_mut(&mut log).transfer_city(first, B);
    let t = &s.tribes()[0];
    assert!(t.report.is_none() && t.muster.is_none());
    assert_eq!(t.delivered.len(), 1);
    assert_eq!(t.delivered[0].city, second);
    s.world_mut(&mut log).remove_city(second);
    assert!(s.tribes()[0].delivered.is_empty());
}
