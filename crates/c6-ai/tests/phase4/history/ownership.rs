use super::*;
use c6_core::UnitKind;
use c6_sim::{CityOrder, DiplomacyOrder, diplomacy::apply_send_envoy};

#[test]
fn last_city_replaces_capital_and_return_stacks_only_once_per_plot() {
    for (last, returning, prior, points) in [
        (false, false, false, 4),
        (true, false, false, 5),
        (true, true, false, 7),
        (true, true, true, 5),
        (false, true, false, 2),
    ] {
        let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, if returning { A } else { B }, 8);
            if returning {
                w.transfer_city(city, B);
            }
            if !last {
                found(w, B, 15);
            }
            if prior {
                w.remember_moment(A, MomentKey::ReturnedCity(plot(8)));
            }
            w.edit_city(city, |c| c.hp = 1);
            w.set_war(A, B, true);
            (city, spawn(w, A, UnitKind::Warrior, 7))
        });
        let expected = score(sim.state(), A) + points;
        attack(&mut sim, unit, 8);
        assert_eq!(score(sim.state(), A), expected);
        sim.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        assert_eq!(score(sim.state(), A), expected);
    }
}

#[test]
fn levy_uses_provider_radius_and_a_tie_can_end_an_enemy_levy() {
    for (enemy, points) in [(12, 1), (13, 2)] {
        let (mut sim, warrior) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, enemy);
                found(w, C, 19);
                w.set_met(A, C);
                w.set_met(B, C);
                w.edit_player(A, |player| player.set_envoys_available(1));
                w.edit_player(B, |player| player.set_envoys_available(2));
                w.add_envoys(A, C, 2);
                w.add_envoys(B, C, 2);
                w.edit_player(A, |player| player.set_gold(20000));
                let warrior = spawn(w, C, UnitKind::Warrior, 18);
                let start = score(w.state(), A);
                apply_send_envoy(w, A, C);
                w.set_war(A, B, true);
                assert_eq!(score(w.state(), A), start + 2);
                warrior
            },
        );
        let baseline = score(sim.state(), A);
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
        )
        .unwrap();
        assert_eq!(score(sim.state(), A), baseline + points);
        assert!(sim.state().units().get(warrior).is_none());
        let warrior = sim.state().diplomacy().levies()[0].units[0];
        assert_eq!(sim.state().units().get(warrior).unwrap().owner, A);
        let mut saved: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = saved.world_mut(&mut context);
        let start = score(w.state(), B);
        apply_send_envoy(&mut w, B, C);
        assert_eq!(w.state().suzerain(C), None);
        assert_eq!(score(w.state(), B), start + 4);
        assert!(w.state().units().get(warrior).is_none());
        let returned = *w.state().players().get(C).unwrap().units.last().unwrap();
        assert_eq!(
            w.state().units().get(returned).unwrap().kind,
            UnitKind::Warrior
        );
        apply_send_envoy(&mut w, B, C);
        assert_eq!(w.state().suzerain(C), Some(B));
        assert_eq!(score(w.state(), B), start + 4);
        assert_eq!(
            w.state()
                .history()
                .iter()
                .filter(|&&(_, key)| key == MomentKey::FirstSuzerain(C))
                .count(),
            1
        );
    }
}
