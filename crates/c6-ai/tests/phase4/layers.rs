use super::*;
use c6_core::ReligionId;

fn religion(w: &mut WorldMut<'_>, owner: PlayerId, holy_city: CityId) -> ReligionId {
    let ids = stock_rules().1;
    let id = w.insert_religion(c6_state::Religion {
        id: ReligionId::NONE,
        founder: owner,
        holy_city,
        founder_belief: ids.belief_tithe,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    });
    w.player_mut(owner).unwrap().religion = Some(id);
    id
}

#[test]
fn a_primary_unit_only_captures_the_builder_in_a_mixed_stack() {
    let ids = stock_rules().1;
    let (mut sim, (unit, stack)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_war(A, B, true);
        let unit = spawn(w, A, ids.warrior, 9);
        let stack = [ids.builder, ids.trader, ids.missionary, ids.spy].map(|k| spawn(w, B, k, 10));
        (unit, stack)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.can_step(unit, plot(10)));
    assert!(
        v.spatial_queries()
            .reach(unit, 1)
            .iter()
            .any(|a| a.plot == plot(10) && a.can_stop)
    );
    sim.execute(A, Command::MoveUnit { unit, to: plot(10) })
        .unwrap();
    assert_eq!(
        stack.map(|id| sim.state().units().get(id).unwrap().owner),
        [A, B, B, B]
    );
}

#[test]
fn separate_civilian_layers_stack_but_do_not_swap_or_form_escorts() {
    let ids = stock_rules().1;
    for kind in [ids.trader, ids.spy, ids.missionary] {
        let (mut sim, (builder, other, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            (
                spawn(w, A, ids.builder, 9),
                spawn(w, A, kind, 10),
                spawn(w, A, ids.warrior, 10),
            )
        });
        assert!(
            sim.validate(
                A,
                &Command::SwapUnits {
                    first: builder,
                    second: other
                }
            )
            .is_err()
        );
        assert!(!c6_sim::movement::can_escort(
            sim.rules(),
            sim.state(),
            A,
            guard,
            other
        ));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.spatial_queries().route(builder, plot(10)).is_some());
        sim.execute(
            A,
            Command::MoveUnit {
                unit: builder,
                to: plot(10),
            },
        )
        .unwrap();
    }
}

#[test]
fn religious_control_depends_on_faith_even_at_peace_and_ignores_military_units() {
    let ids = stock_rules().1;
    for (kind, same, war, stops) in [
        (ids.apostle, false, false, true),
        (ids.missionary, true, true, false),
        (ids.warrior, false, true, false),
    ] {
        let (mut sim, mover) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 20);
            let first = religion(w, A, home);
            let second = religion(w, B, away);
            if war {
                w.set_war(A, B, true);
            }
            let mover = spawn(w, A, ids.missionary, 9);
            let source = spawn(w, B, kind, 11);
            w.edit_unit(mover, |u| u.religion = Some(first));
            if kind != ids.warrior {
                w.edit_unit(source, |u| {
                    u.religion = Some(if same { first } else { second })
                });
            }
            mover
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries();
        let a = q
            .reach(mover, 1)
            .iter()
            .find(|a| a.plot == plot(10))
            .unwrap();
        assert_eq!(a.remaining.is_zero(), stops);
        let expected = a.remaining;
        sim.execute(
            A,
            Command::MoveUnit {
                unit: mover,
                to: plot(10),
            },
        )
        .unwrap();
        assert_eq!(sim.state().units().get(mover).unwrap().movement, expected);
    }
}
