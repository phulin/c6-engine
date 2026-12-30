use c6_rules::{Leader, barbarians::TribeKind};
use c6_sim::{MatchConfig, Simulator};

// Regression for the README driver. The stock setup consumes its draws
// before either the major orders or the first camp placement.
#[test]
fn duel_first_two_camps_follow_the_opening_draws() {
    let mut runner = c6_ai::stock_heuristic_runner(
        Simulator::new_stock_with_setup(
            MatchConfig::default(),
            c6_sim::StockSetup {
                leaders: &[Leader::Trajan, Leader::QinShiHuang],
                ..Default::default()
            },
        )
        .unwrap(),
    );
    assert!(runner.sim.state().camps().is_empty());
    let initial = runner.sim.state().rng().gameplay;
    assert_eq!((initial.call_count(), initial.seed()), (919, 1541861808));
    // The three barbarian grants each select research before camp
    // placement. Each city-state then rolls twice on its second patrol.
    let selectors: [&[(usize, u16, u16)]; 2] = [
        &[(4, 5, 0), (4, 6, 4), (4, 5, 1)],
        &[(2, 6, 2), (2, 6, 2), (3, 5, 4), (3, 5, 4)],
    ];
    for (turn, plot, kind, number, calls, seed) in [
        (1, 762, TribeKind::Melee, 4, 928, 941507425),
        (2, 433, TribeKind::Naval, 1, 942, 1470285147),
    ] {
        let mut draws = Vec::new();
        drive(&mut runner, turn, |actor, _, _, forced, log| {
            assert!(!forced);
            for &(bound, roll) in log {
                draws.push((actor.index(), bound, roll));
            }
        })
        .unwrap();
        assert_eq!(draws, selectors[turn as usize - 1]);
        let s = runner.sim.state();
        assert_eq!(s.camps().len(), turn as usize);
        let tribe = s.tribes().last().unwrap();
        assert_eq!(
            (tribe.camp.index(), tribe.name.kind, tribe.name.number),
            (plot, kind, number)
        );
        let rng = s.rng().gameplay;
        assert_eq!((rng.call_count(), rng.seed()), (calls, seed));
    }
}

#[test]
fn newly_settled_minors_invest_in_monuments_before_builder_contracts() {
    use c6_ai::NpcDriver;
    use c6_sim::Command;
    use c6_sim::state::{PlayerKind, ProductionItem};
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let mut npc = NpcDriver::new();
    let monument = ProductionItem::Building(c6_core::BuildingKind::Monument);
    let builder = ProductionItem::Unit(c6_core::UnitKind::Builder);
    let mut checked = 0;
    while sim.state().turn() <= 10 {
        let actor = sim.state().active_player();
        let p = sim.state().players().get(actor).unwrap();
        if p.kind == PlayerKind::Major {
            sim.execute(actor, Command::ForceEndTurn).unwrap();
            continue;
        }
        if p.kind == PlayerKind::CityState {
            let turn = sim.state().turn();
            let (rate, completion) = match actor.index() {
                2 => (250, 9),
                3 => (300, 8),
                _ => unreachable!(),
            };
            let city = sim.state().cities().get(p.capital);
            let front = city
                .and_then(|c| c.active_order())
                .map(|o| (o.item, o.progress));
            // The vacant turn banks one base yield. Resuming the Monument
            // after training also restores its first turn of investment.
            let expected = match turn {
                1 => None,
                2 => Some((monument, rate)),
                3 => {
                    assert_eq!(city.unwrap().production_overflow, rate);
                    None
                }
                t if t < completion => Some((builder, (t as i32 - 2) * 3 * rate)),
                t if t == completion => None,
                t => Some((monument, rate + (t - completion) as i32 * 300)),
            };
            assert_eq!(front, expected, "{actor:?} turn {turn}");
            checked += 1;
        }
        for step in 0..128 {
            let d = npc.decide(&sim);
            let end = d.command() == &Command::EndTurn;
            sim.execute_decision(actor, d).unwrap();
            if end {
                break;
            }
            assert!(step < 127);
            if sim.state().turn() == 1 {
                npc = NpcDriver::from_state(
                    bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap(),
                );
            }
        }
    }
    assert_eq!(checked, 20);
}

#[path = "support/drive.rs"]
mod offline;
use offline::drive;
