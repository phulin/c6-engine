use super::*;
use c6_rules::{Leader, Unlock};
use c6_sim::MatchConfig;

fn open(leader: Leader) -> (Simulator, CityId) {
    let mut sim = Simulator::new_stock_with_leaders(MatchConfig::default(), &[leader])
        .with_runtime_verification(true);
    let settler = sim.state().players().get(A).unwrap().units[0];
    sim.execute(
        A,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let city = sim.state().players().get(A).unwrap().capital;
    (sim, city)
}

#[test]
fn every_leader_has_a_legal_start_and_typed_unlocks() {
    let (rules, ids) = stock_rules();
    for l in Leader::ALL {
        let (sim, city) = open(l);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.leader, Some(l));
        assert_eq!(sim.state().players().get(B).unwrap().leader, None);
        for &unlock in &rules.leader(Some(l)).unwrap().unlocks {
            match unlock {
                Unlock::Unit(k, _) => assert!(
                    rules.unit(k).flags.unique && p.unique_units.contains(k.index()),
                    "{l:?} {k:?}"
                ),
                Unlock::Building(k, _) => assert!(
                    rules.building(k).unique && p.unique_buildings.contains(k.index()),
                    "{l:?} {k:?}"
                ),
                Unlock::District(k, _) => assert!(
                    rules.district(k).unique && p.unique_districts.contains(k.index()),
                    "{l:?} {k:?}"
                ),
            }
        }
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.has_building(ids.monument), l == Leader::Trajan);
        if l == Leader::Kupe {
            assert_eq!(c.population, 2);
            assert!(p.has_tech(ids.sailing) && p.has_tech(ids.shipbuilding));
            assert!(
                p.units
                    .iter()
                    .any(|&id| sim.state().units().get(id).unwrap().kind == ids.builder)
            );
        }
        if l == Leader::Dido {
            assert!(p.tech_boosts.contains(ids.writing.index()));
        }
    }
}

#[test]
fn roman_legion_replaces_swordsmen_in_both_production_and_upgrade_after_reload() {
    use c6_state::ProductionItem::Unit;
    let (sim, city) = open(Leader::Trajan);
    let (rules, ids) = stock_rules();
    let legion = rules
        .leader(Some(Leader::Trajan))
        .unwrap()
        .unit(ids.swordsman);
    assert_ne!(legion, ids.swordsman);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let p = w.player_mut(A).unwrap();
    p.techs.insert(ids.iron_working.index());
    p.strategic_stock[ids.iron.index()] = 20;
    p.gold = 100000;
    let warrior = p.units[0];
    let state = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let sim = Simulator::from_snapshot(state);
    let items = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .producible_items(city);
    assert!(items.contains(&Unit(legion)) && !items.contains(&Unit(ids.swordsman)));
    let plan = economy::actions::prepare_upgrade(rules, sim.state(), A, warrior).unwrap();
    assert_eq!(plan.next_kind, legion);
}
