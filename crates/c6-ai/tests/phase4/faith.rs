use super::*;
use c6_core::BeliefId;
use c6_state::ProductionItem;

fn belief(key: &str) -> BeliefId {
    stock_rules()
        .0
        .beliefs
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .id
}

#[test]
fn pantheon_grants_one_free_unit_without_charging_population() {
    let (r, ids) = stock_rules();
    assert_eq!(r.beliefs.len(), 63);
    for (belief, kind) in [
        (ids.belief_religious_settlements, ids.settler),
        (ids.belief_fertility_rites, ids.builder),
    ] {
        let (mut sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            w.edit_city(city, |c| c.population = 3);
            w.player_mut(A).unwrap().faith = 5000;
            city
        });
        sim.execute(A, Command::FoundPantheon { belief }).unwrap();
        assert_eq!(sim.state().cities().get(home).unwrap().population, 3);
        assert_eq!(
            sim.state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == kind && u.owner == A)
                .count(),
            1
        );
        assert!(sim.execute(A, Command::FoundPantheon { belief }).is_err());
    }
}

#[test]
fn evangelization_controls_worship_and_faith_purchases() {
    let (r, ids) = stock_rules();
    let (mut sim, (home, prophet)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 18);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            home,
            ProductionItem::District {
                kind: ids.holy_site,
                plot: plot(3),
            },
        );
        w.set_terrain(plot(4), Terrain::Mountain, false);
        w.add_city_building(home, ids.shrine);
        w.add_city_building(home, ids.temple);
        w.player_mut(A).unwrap().faith = 100_000;
        (home, spawn(w, A, ids.great_prophet, 3))
    });
    let before = economy::city_yields(r, sim.state(), home);
    sim.execute(
        A,
        Command::FoundReligion {
            prophet,
            founder_belief: ids.belief_tithe,
            follower_belief: ids.belief_work_ethic,
        },
    )
    .unwrap();
    let after = economy::city_yields(r, sim.state(), home);
    assert!(after.production > before.production);
    let mosque = ProductionItem::Building(r.belief(belief("mosque")).worship_building.unwrap());
    assert!(economy::can_produce(r, sim.state(), home, mosque).is_err());
    for key in ["mosque", "holy_order"] {
        sim.execute(
            A,
            Command::PurchaseFaith {
                city: home,
                unit: ids.apostle,
            },
        )
        .unwrap();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let apostle = view
            .owned_units()
            .find(|(_, u)| u.kind == ids.apostle)
            .unwrap()
            .0;
        let available = view.evangelizable_beliefs(apostle).collect::<Vec<_>>();
        assert!(available.contains(&belief(key)));
        assert_eq!(available.contains(&belief("cathedral")), key == "mosque");
        sim.execute(
            A,
            Command::EvangelizeBelief {
                apostle,
                belief: belief(key),
            },
        )
        .unwrap();
        assert!(sim.state().units().get(apostle).is_none());
    }
    economy::can_produce(r, sim.state(), home, mosque).unwrap();
    let other = ProductionItem::Building(r.belief(belief("wat")).worship_building.unwrap());
    assert!(economy::can_produce(r, sim.state(), home, other).is_err());
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, sim.state(), home, ids.missionary),
        Ok(5250)
    );
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(&restored, sim.state());
}
