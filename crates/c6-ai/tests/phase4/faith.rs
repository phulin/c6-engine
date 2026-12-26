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

#[test]
fn theological_combat_uses_faith_affiliation_without_requiring_war() {
    let (r, ids) = stock_rules();
    let debater = r
        .promotions
        .iter()
        .find(|d| d.key == "debater")
        .unwrap()
        .kind;
    let (mut sim, (attacker, defender, near, far, first, second)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, B, 10);
            let far = found(w, B, 20);
            let first = w.insert_religion(c6_state::Religion {
                id: c6_core::ReligionId::NONE,
                founder: A,
                holy_city: home,
                founder_belief: ids.belief_tithe,
                follower_belief: ids.belief_work_ethic,
                worship: None,
                enhancer: None,
            });
            let second = w.insert_religion(c6_state::Religion {
                id: c6_core::ReligionId::NONE,
                founder: B,
                holy_city: near,
                founder_belief: belief("pilgrimage"),
                follower_belief: ids.belief_choral_music,
                worship: None,
                enhancer: None,
            });
            let attacker = spawn(w, A, ids.apostle, 7);
            let defender = spawn(w, B, ids.missionary, 8);
            let friend = spawn(w, B, ids.apostle, 6);
            w.edit_unit(attacker, |u| {
                u.religion = Some(first);
                u.promotions.insert(debater.index());
            });
            w.edit_unit(defender, |u| {
                u.religion = Some(second);
                u.hp = 5;
            });
            w.edit_unit(friend, |u| u.religion = Some(first));
            (attacker, defender, near, far, first, second)
        });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let attacks = view.legal_attacks(attacker);
    assert_eq!(attacks.len(), 1);
    assert_eq!(attacks[0].mode, AttackMode::Theological);
    assert_eq!(attacks[0].forecast.attacker_strength, 130);
    assert_eq!(attacks[0].target_plot, plot(8));
    assert!(attacks[0].forecast.attacker_damage > 0);
    sim.execute(
        A,
        Command::Attack {
            attacker,
            mode: AttackMode::Theological,
            plot: plot(8),
        },
    )
    .unwrap();
    let state = sim.state();
    assert!(!state.is_at_war(A, B));
    assert!(state.units().get(defender).is_none());
    assert_eq!(state.units().get(attacker).unwrap().plot, plot(7));
    assert!(
        state
            .cities()
            .get(far)
            .unwrap()
            .religion_pressure
            .is_empty()
    );
    let c = state.cities().get(near).unwrap();
    assert!(c.religion_pressure.contains(&(first, 250)));
    assert!(c.religion_pressure.contains(&(second, 150)));
    assert_eq!(c.majority_religion(), Some(first));
}
