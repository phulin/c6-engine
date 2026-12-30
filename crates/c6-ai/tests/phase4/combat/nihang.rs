use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::{BuildingKind, UnitKind};
use c6_rules::{CityState, UnitClass};
use c6_sim::CityOrder;
use c6_sim::state::ProductionItem;

fn kind() -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.promotion_class == UnitClass::Nihang)
        .unwrap()
        .kind
}

fn promotion(key: &str) -> c6_core::PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

fn cities(w: &mut WorldMut<'_>) -> CityId {
    let home = found(w, A, 2);
    found(w, B, 13);
    found(w, C, 21);
    w.edit_player(C, |player| player.city_state = Some(CityState::Lahore));
    w.set_met(A, C);
    w.add_envoys(A, C, 3);
    w.set_war(A, B, true);
    home
}

fn building(w: &mut WorldMut<'_>, city: CityId, key: &str) {
    let kind = stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind;
    w.edit_city(city, |c| {
        c.buildings.insert(kind.index());
    });
}

fn forecast(sim: &Simulator, id: UnitId) -> i32 {
    PlayerView::from_simulator(sim, A)
        .unwrap()
        .iter_legal_attacks(id)
        .find(|p| p.target_plot == plot(8))
        .unwrap()
        .forecast
        .attacker_strength
}

#[test]
fn faith_only_cost_scales_by_research_and_ties_remove_the_unlock() {
    let r = stock_rules();
    for (techs, civics, expected) in [(0, 0, 20000), (10, 0, 27000), (0, 61, 80000)] {
        let (mut sim, home) = scenario(&[Major, Major, Minor], |w| {
            let home = cities(w);
            w.edit_player_facts(A, |p| {
                for n in 0..techs {
                    p.techs.insert(c6_core::TechKind::new(n as u16).index());
                }
                for n in 0..civics {
                    p.civics.insert(c6_core::CivicKind::new(n as u16).index());
                }
            });
            w.edit_player(A, |p| {
                p.set_faith(expected);
                p.set_gold(1_000_000);
                for _ in 0..4 {
                    p.record_training(kind());
                }
            });
            home
        });
        let unit = kind();
        assert!(!r.trainable_units.contains(&unit));
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .purchase_cost(
                    home,
                    ProductionItem::Unit(unit),
                    c6_sim::economy::Currency::Gold
                )
                .is_none()
        );
        assert!(
            sim.validate(
                A,
                &Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city: home,
                    item: ProductionItem::Unit(unit)
                })
            )
            .is_err()
        );
        assert!(economy::can_produce(r, sim.state(), home, ProductionItem::Unit(unit)).is_err());
        assert_eq!(
            PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
                home,
                c6_sim::state::ProductionItem::Unit(unit),
                c6_sim::economy::Currency::Faith
            ),
            Some(expected)
        );
        let cmd = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city: home,
            item: c6_sim::state::ProductionItem::Unit(unit),
        });
        let mut tied = sim.snapshot();
        tied.world_mut(&mut c6_sim::SimRuntime::setup())
            .add_envoys(B, C, 3);
        let tied = Simulator::from_snapshot(tied);
        assert!(tied.validate(A, &cmd).is_err());
        assert_eq!(
            PlayerView::from_simulator(&tied, A).unwrap().purchase_cost(
                home,
                c6_sim::state::ProductionItem::Unit(unit),
                c6_sim::economy::Currency::Faith
            ),
            None
        );
        let before = sim
            .state()
            .players()
            .get(A)
            .unwrap()
            .strategic_stock
            .clone();
        sim.execute(A, cmd).unwrap();
        let owner = sim.state().players().get(A).unwrap();
        assert_eq!(owner.faith, 0);
        assert_eq!(owner.strategic_stock, before);
        assert_eq!(owner.unit_built_count(unit), 5);
        let trained = sim
            .state()
            .units()
            .get(*owner.units.last().unwrap())
            .unwrap();
        assert_eq!((trained.kind, trained.plot), (unit, plot(2)));
    }
}

#[test]
fn empire_building_grants_are_distinct_and_live_without_suzerainty() {
    let r = stock_rules();
    let (sim, id) = scenario(&[Major, Major, Minor], |w| {
        let home = cities(w);
        let unit = spawn(w, A, kind(), 7);
        spawn(w, B, UnitKind::Warrior, 8);
        let other = found(w, A, 17);
        for b in ["barracks", "armory", "military_academy"] {
            building(w, home, b);
        }
        building(w, other, "barracks");
        w.remove_envoys(A, C, 3);
        unit
    });
    assert_eq!(forecast(&sim, id), 70);
    let mut s = sim.snapshot();
    let cities = s.players().get(A).unwrap().cities.clone();
    for (i, city) in cities.into_iter().enumerate() {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_city(city, |c| {
                c.pillaged_buildings.insert(BuildingKind::Barracks.index());
            });
        let sim = Simulator::from_snapshot(s.clone());
        assert_eq!(forecast(&sim, id), if i == 0 { 70 } else { 55 });
    }
    let stable = r.buildings.iter().find(|b| b.key == "stable").unwrap().kind;
    let home = s.players().get(A).unwrap().cities[0];
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(home, |c| {
            c.buildings.remove(BuildingKind::Barracks.index());
            c.buildings.insert(stable.index());
        });
    assert_eq!(forecast(&Simulator::from_snapshot(s), id), 55);
}

#[test]
fn special_tree_checks_flanks_wounds_movement_and_actual_lahore_control() {
    let r = stock_rules();
    let (sim, id) = scenario(&[Major, Major, Minor], |w| {
        cities(w);
        let unit = spawn(w, A, kind(), 7);
        spawn(w, B, UnitKind::Warrior, 8);
        w.edit_unit(unit, |u| {
            u.xp = 15;
        });
        unit
    });
    let flanked = promotion("nihang_flanked_bonus");
    let faith = promotion("nihang_faith_for_victories");
    let options = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_promotions(id)
        .collect::<Vec<_>>();
    assert_eq!(options, [flanked, faith]);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_unit(id, |u| {
        for p in [
            flanked,
            promotion("nihang_movement_bonus"),
            promotion("nihang_no_wounded_penalty"),
            promotion("nihang_suzerain_combat_bonus"),
        ] {
            u.promotions.insert(p.index());
        }
        u.hp = 20;
    });
    assert_eq!(
        c6_sim::movement::max_movement(r, w.state(), id),
        MovementPoints::from_whole(3)
    );
    assert_eq!(
        forecast(&Simulator::from_snapshot(w.state().clone()), id),
        35
    );
    spawn(&mut w, C, UnitKind::Warrior, 6);
    c6_sim::visibility::refresh_all(&mut w);
    assert_eq!(
        forecast(&Simulator::from_snapshot(w.state().clone()), id),
        42
    );
    w.add_envoys(B, C, 3);
    assert_eq!(forecast(&Simulator::from_snapshot(s), id), 32);
}

#[test]
fn victory_faith_uses_half_of_defeated_base_strength_rounded_down() {
    let (mut sim, id) = scenario(&[Major, Major, Minor], |w| {
        cities(w);
        let unit = spawn(w, A, kind(), 7);
        let victim = spawn(w, B, UnitKind::Spearman, 8);
        w.edit_unit(victim, |u| u.hp = 1);
        w.edit_unit(unit, |u| {
            u.promotions
                .insert(promotion("nihang_faith_for_victories").index());
        });
        unit
    });
    attack(&mut sim, id, 8);
    assert_eq!(sim.state().players().get(A).unwrap().faith, 1200);
}
