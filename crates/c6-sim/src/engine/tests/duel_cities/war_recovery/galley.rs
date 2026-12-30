//! Isolate the two native attacks from NPC routing and unrelated RNG draws.
use super::*;
use crate::{SeatDifficulty, StockSetup};
use c6_core::{PlotId, StockRng};
use c6_rules::Difficulty;

#[test]
fn native_galley_hits_and_rome_repairs_after_barbarians() {
    let (r, i) = stock_rules();
    let start = Simulator::new_stock_with_setup(
        Default::default(),
        StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            seats: &[SeatDifficulty {
                human: true,
                difficulty: Some(Difficulty::Prince),
            }; 2],
            difficulty: Difficulty::Prince,
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let barb = PlayerId::new(4);
    let plot = PlotId::new(741);
    for (turn, from, calls, retaliation, hit) in [(9, 785, 1320, 18, 34), (20, 742, 1662, 25, 37)] {
        let mut s = start.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let p = w.state().players().get(ROME).unwrap();
        let (settler, warrior) = (p.units[0], p.units[1]);
        let site = lifecycle::can_found_city(r, w.state(), ROME, settler).unwrap();
        lifecycle::apply_found_city(r, i, &mut w, ROME, settler, site, String::new());
        w.move_unit(warrior, plot);
        let city = capital(w.state(), ROME);
        let center = w.state().board().district(plot).unwrap();
        let attacker = spawn_unit(r, &mut w, barb, i.galley, PlotId::new(from), None);
        let mut rng = StockRng::from_seed(1);
        for _ in 0..calls {
            rng.advance();
        }
        *w.gameplay_rng() = rng;
        let mut sim = resume(&s, barb, turn);
        let plan = combat::prepare_unit_attack(
            r,
            sim.state(),
            sim.runtime(),
            barb,
            attacker,
            AttackMode::Melee,
            plot,
        )
        .unwrap();
        let forecast = combat::forecast_attack(r, sim.state(), sim.runtime(), plan);
        assert_eq!(
            (forecast.attacker_strength, forecast.defender_strength),
            (30, 23)
        );
        let result = sim
            .execute(
                barb,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    plot,
                    mode: AttackMode::Melee,
                }),
            )
            .unwrap();
        assert!(
            result.events.iter().any(|e| matches!(
                e,
                GameEvent::CombatResolved {
                    attacker_damage,
                    defender_damage,
                    ..
                } if (*attacker_damage, *defender_damage) == (retaliation, hit)
            )),
            "{:?}",
            result.events
        );
        assert_eq!(sim.state().rng().gameplay.call_count(), calls + 3);
        let damage = |s: &GameState| {
            let c = s.cities().get(city).unwrap();
            (
                i32::from(c.max_hp - c.hp),
                c.outer_max_hp - c.outer_hp,
                s.districts().get(center).unwrap().last_damage_turn,
            )
        };
        assert_eq!(damage(sim.state()), (hit, 0, Some(turn)));
        sim.execute(barb, Command::EndTurn).unwrap();
        assert_eq!(damage(sim.state()), (hit - 20, 0, Some(turn)));
    }
}
