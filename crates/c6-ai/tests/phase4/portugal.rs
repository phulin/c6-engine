use super::*;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, UnitKind};
use c6_rules::{DistrictRole, Leader, Unlock};
use c6_sim::state::ProductionItem;

fn unique(leader: Leader) -> UnitKind {
    stock_rules()
        .leader(Some(leader))
        .unwrap()
        .unlocks
        .iter()
        .find_map(|u| match *u {
            Unlock::Unit(k, _) => Some(k),
            _ => None,
        })
        .unwrap()
}

fn choose(w: &mut WorldMut<'_>, leader: Leader) {
    let p = w.player_facts_mut(A).unwrap();
    p.leader = Some(leader);
    let p = w.player_mut(A).unwrap();
    p.unique_units.insert(unique(leader).index());
}

fn complete(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn hammurabi_rewards_only_the_first_completed_district_of_each_type() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Hammurabi);
        let capital = found(w, A, 3);
        let second = found(w, A, 11);
        found(w, B, 21);
        let district = |kind, x| ProductionItem::District {
            kind,
            plot: plot(x),
        };
        let before = w.state().players().get(A).unwrap().envoys_available;
        complete(w, capital, district(DistrictKind::Campus, 4));
        let campus = w.state().board().district(plot(4)).unwrap();
        assert!(
            w.state()
                .cities()
                .get(capital)
                .unwrap()
                .has_building(BuildingKind::Library)
        );
        w.edit_district(campus, |d| d.pillaged = true);
        complete(w, second, district(DistrictKind::Campus, 12));
        assert!(
            !w.state()
                .cities()
                .get(second)
                .unwrap()
                .has_building(BuildingKind::Library)
        );
        complete(w, second, district(DistrictKind::Encampment, 10));
        assert!(
            w.state()
                .cities()
                .get(second)
                .unwrap()
                .has_building(BuildingKind::Barracks)
        );
        assert_eq!(w.state().players().get(A).unwrap().envoys_available, before);
        complete(w, capital, district(DistrictKind::Aqueduct, 2));
        assert_eq!(
            w.state().players().get(A).unwrap().envoys_available,
            before + 1
        );
        let plaza = r
            .districts
            .iter()
            .find(|d| d.role == DistrictRole::Government)
            .unwrap()
            .kind;
        complete(w, capital, district(plaza, 5));
        assert_eq!(
            w.state().players().get(A).unwrap().envoys_available,
            before + 2
        );
        assert!(r.buildings.iter().filter(|b| b.district == plaza).all(|b| {
            !w.state()
                .cities()
                .get(capital)
                .unwrap()
                .has_building(b.kind)
        }));
    });
}

#[test]
fn sabum_is_additional_and_targets_both_cavalry_classes_in_attack_and_defense() {
    use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
    let r = stock_rules();
    let sabum = unique(Leader::Hammurabi);
    for (enemy, expect) in [
        (UnitKind::Knight, 34),
        (UnitKind::Horseman, 34),
        (UnitKind::Warrior, 17),
    ] {
        let (sim, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            choose(w, Leader::Hammurabi);
            let a = found(w, A, 3);
            let b = found(w, B, 19);
            for (city, k, ok) in [
                (a, sabum, true),
                (a, UnitKind::Warrior, true),
                (b, sabum, false),
            ] {
                assert_eq!(
                    economy::can_produce(r, w.state(), city, ProductionItem::Unit(k)).is_ok(),
                    ok
                );
            }
            (spawn(w, A, sabum, 10), spawn(w, B, enemy, 11))
        });
        for (attack, from, to) in [(true, 10, 11), (false, 11, 10)] {
            assert_eq!(
                evaluate_unit_strength(
                    sim.world(),
                    unit,
                    attack,
                    AttackMode::Melee,
                    Some(CombatTarget::Unit(other)),
                    plot(from),
                    plot(to)
                ),
                expect
            );
        }
    }
}

#[test]
fn nau_replaces_the_caravel_with_two_charges_and_a_promotion() {
    let r = stock_rules();
    let nau = unique(Leader::Joao);
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Joao);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let city = found(w, A, 3);
        found(w, B, 20);
        assert!(economy::can_produce(r, w.state(), city, ProductionItem::Unit(nau)).is_err());
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::Cartography.index());
        assert!(
            economy::can_produce(r, w.state(), city, ProductionItem::Unit(UnitKind::Caravel))
                .is_err()
        );
        assert!(economy::can_produce(r, w.state(), city, ProductionItem::Unit(nau)).is_ok());
        complete(w, city, ProductionItem::Unit(nau));
        city
    });
    let ship = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == nau)
        .unwrap()
        .1;
    assert_eq!(ship.charges, 2);
    assert!(ship.can_promote());
    assert_eq!(sim.state().cities().get(city).unwrap().owner, ship.owner);
}

#[test]
fn joao_gains_capacity_only_once_for_each_major_contact() {
    let (sim, base) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            choose(w, Leader::Joao);
            found(w, A, 3);
            found(w, B, 13);
            found(w, C, 21);
            spawn(w, A, unique(Leader::Joao), 15);
            spawn(w, A, unique(Leader::Joao), 19);
            w.state().players().get(A).unwrap().trade_capacity
        },
    );
    assert!(sim.state().diplomacy().has_met(A, B));
    assert!(sim.state().diplomacy().has_met(A, C));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.trade_capacity, base + 1);
    let resumed = Simulator::from_snapshot(sim.snapshot());
    assert_eq!(
        resumed.state().players().get(A).unwrap().trade_capacity,
        p.trade_capacity
    );
}

#[test]
fn international_routes_need_water_while_domestic_trade_keeps_land_range() {
    let (sim, (foreign, domestic, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        choose(w, Leader::Joao);
        let (_, foreign, trader) = trade::setup(w, 16);
        let domestic = found(w, A, 8);
        (foreign, domestic, trader)
    });
    assert!(!trade::allowed(&sim, trader, foreign));
    assert!(trade::allowed(&sim, trader, domestic));
}

#[test]
fn feitoria_pays_host_and_scales_portuguese_trade_on_early_water_routes() {
    let r = stock_rules();
    for charges in [1, 2] {
        let (mut sim, (origin, dest, trader, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
            choose(w, Leader::Joao);
            for x in 3..15 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let (origin, dest, trader) = trade::setup(w, 15);
            w.set_open_borders(B, A, true);
            w.set_resource(plot(13), ResourceKind::Fish);
            let ship = spawn(w, A, unique(Leader::Joao), 14);
            w.edit_unit(ship, |u| u.charges = charges);
            (origin, dest, trader, ship)
        });
        assert!(trade::allowed(&sim, trader, dest));
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.legal_improvements(ship),
            vec![ImprovementKind::Feitoria]
        );
        let before = economy::trade::route_yields(r, sim.state(), origin, dest);
        let host = economy::plot_yields(r, sim.state(), plot(14), Some(B));
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder: ship,
                improvement: ImprovementKind::Feitoria,
            }),
        )
        .unwrap();
        let u = sim.state().units().get(ship).unwrap();
        assert_eq!(u.charges, charges - 1);
        assert!(u.movement.is_zero());
        let local = economy::plot_yields(r, sim.state(), plot(14), Some(B));
        assert_eq!(
            (local.production - host.production, local.gold - host.gold),
            (100, 400)
        );
        let after = economy::trade::route_yields(r, sim.state(), origin, dest);
        assert_eq!(
            (
                after.production - before.production,
                after.gold - before.gold
            ),
            (150, 600)
        );
        trade::send(&mut sim, trader, dest);
        let resumed = Simulator::from_snapshot(sim.snapshot());
        assert_eq!(
            economy::trade::route_yields(r, resumed.state(), origin, dest),
            after
        );
    }
}

#[test]
fn feitoria_requires_open_foreign_coast_a_revealed_resource_and_separation() {
    for (open, resource, nearby, terrain, owner, ok) in [
        (false, ResourceKind::Fish, false, Terrain::Coast, B, false),
        (true, ResourceKind::Iron, false, Terrain::Coast, B, false),
        (true, ResourceKind::Fish, true, Terrain::Coast, B, false),
        (true, ResourceKind::Fish, false, Terrain::Ocean, B, false),
        (true, ResourceKind::Fish, false, Terrain::Coast, A, false),
        (true, ResourceKind::Fish, false, Terrain::Coast, B, true),
    ] {
        let (sim, ship) = scenario(&[PlayerKind::Major; 2], |w| {
            choose(w, Leader::Joao);
            found(w, A, 3);
            found(w, owner, 15);
            w.set_met(A, B);
            w.set_open_borders(B, A, open);
            w.set_terrain(plot(14), terrain, false);
            w.set_terrain(plot(13), Terrain::Coast, false);
            w.set_resource(plot(13), resource);
            if nearby {
                w.set_improvement(plot(13), ImprovementKind::Feitoria);
            }
            spawn(w, A, unique(Leader::Joao), 14)
        });
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .legal_improvements(ship)
                .contains(&ImprovementKind::Feitoria),
            ok
        );
    }
}
