use super::*;
use c6_ai::NpcDriver;
use c6_rules::{CityState, CityStateCategory};
use c6_state::ProductionItem;

fn minor(setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, CityId) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let (_, i) = stock_rules();
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 11);
            w.edit_city(city, |c| c.queue.clear());
            {
                let mut p = w.player_mut(C).unwrap();
                p.set_current_tech(Some(i.rocketry));
                p.set_current_civic(Some(i.c_foreign_trade));
                p.set_gold(0);
            }
            w.set_active_player(C);
            setup(w, city);
            city
        },
    )
}

fn next(sim: &Simulator, driver: &mut NpcDriver) -> Command {
    driver.choose_command(
        &PlayerView::from_simulator(sim, C).unwrap(),
        &mut c6_core::Rng::from_seed(235),
    )
}
#[test]
fn worker_contract_uses_an_open_task_or_existing_builder_and_survives_checkpoint() {
    let (_, i) = stock_rules();
    for rich in [false, true] {
        let (mut sim, city) = minor(|w, _| {
            w.set_resource(plot(12), i.wheat);
            if rich {
                w.player_mut(C).unwrap().set_gold(50000);
            }
        });
        let mut driver = NpcDriver::new();
        let item = ProductionItem::Unit(i.builder);
        let expected = if rich {
            CityOrder::PurchaseGold { city, item }
        } else {
            CityOrder::SetProduction { city, item }
        };
        let cmd = next(&sim, &mut driver);
        assert_eq!(cmd, Command::City(expected));
        sim.execute(C, cmd).unwrap();
        let bytes = serde_json::to_vec(driver.state()).unwrap();
        let mut restored = NpcDriver::from_state(serde_json::from_slice(&bytes).unwrap());
        let after = next(&sim, &mut driver);
        assert_eq!(after, next(&sim, &mut restored));
        assert_eq!(driver.state(), restored.state());
        assert!(
            !matches!(after, Command::City(CityOrder::SetProduction{item:k,..}|CityOrder::PurchaseGold{item:k,..}) if k==item)
        );
        sim.execute(C, after).unwrap();
    }
}

#[test]
fn scientific_minor_builds_its_own_specialty_and_skips_other_categories() {
    let (_, i) = stock_rules();
    let (mut sim, city) = minor(|w, _| {
        spawn(w, C, i.builder, 11);
        let mut p = w.player_mut(C).unwrap();
        p.set_city_state(
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        p.insert_tech(i.writing);
        p.insert_tech(i.bronze_working);
    });
    let cmd = next(&sim, &mut NpcDriver::new());
    assert!(
        matches!(&cmd,Command::City(CityOrder::SetProduction{city:id,item:ProductionItem::District{kind,..}}) if *id==city && *kind==i.campus),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}
#[test]
fn visible_attack_spends_from_full_balance_without_an_empty_queue() {
    let (_, i) = stock_rules();
    let (mut sim, city) = minor(|w, city| {
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, i.knight, 12);
        w.edit_city(city, |c| {
            c.hp -= 20;
            c.queue.push(c6_state::ProductionOrder {
                item: ProductionItem::Building(i.monument),
                cost: 6000,
                progress: 200,
                fraction: 0,
            });
        });
        w.player_mut(C).unwrap().set_gold(16000);
    });
    let cmd = next(&sim, &mut NpcDriver::new());
    assert!(
        matches!(&cmd,Command::City(CityOrder::PurchaseGold{city:id,item:ProductionItem::Unit(k)}) if *id==city && stock_rules().0.unit(*k).is_combat()),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].progress,
        200
    );
}
