use super::*;
use c6_core::{CivicKind, ImprovementKind, TechKind, UnitKind};
use c6_rules::Feature;
use c6_sim::state::ProductionOrder;
use c6_sim::{CityOrder, DiplomacyOrder, UnitOrder};

fn permit(w: &mut WorldMut<'_>) {
    let tech = stock_rules()
        .improvement(ImprovementKind::Airstrip)
        .prereq_tech
        .unwrap();
    w.edit_player_facts(A, |facts| facts.techs.insert(tech.index()));
}

pub(super) fn open_turn(w: &mut WorldMut<'_>, city: CityId) {
    let r = stock_rules();
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Warrior),
            cost: 100000,
            progress: 100,
            fraction: 0,
        })
    });
    w.edit_player(A, |p| {
        p.set_current_tech(Some(TechKind::Rocketry));
        p.set_current_civic(Some(r.civics.last().unwrap().kind));
    });
}

fn station(w: &mut WorldMut<'_>, actor: PlayerId, x: u32) -> UnitId {
    w.set_improvement_by(plot(x), ImprovementKind::Airstrip, Some(actor));
    let plane = spawn(w, actor, UnitKind::Fighter, x);
    w.base_aircraft(plane, Base::Airstrip(plot(x)));
    plane
}

#[test]
fn engineer_requires_flight_flat_unobstructed_land_and_own_or_neutral_territory() {
    for (x, hill, feature, tech, engineer, valid) in [
        (4, false, Feature::None, false, true, false),
        (4, false, Feature::None, true, false, false),
        (4, true, Feature::None, true, true, false),
        (4, false, Feature::Woods, true, true, false),
        (4, false, Feature::None, true, true, true),
        (3, false, Feature::VolcanicSoil, true, true, true),
        (12, false, Feature::None, true, true, false),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 13);
            if tech {
                permit(w);
            }
            w.set_terrain(plot(x), Terrain::Grassland, hill);
            w.set_feature(plot(x), feature);
            spawn(
                w,
                A,
                if engineer {
                    UnitKind::MilitaryEngineer
                } else {
                    UnitKind::Builder
                },
                x,
            )
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.legal_improvements(unit)
                .contains(&ImprovementKind::Airstrip),
            valid
        );
        assert_eq!(
            sim.execute(
                A,
                Command::Unit(UnitOrder::ImproveTile {
                    builder: unit,
                    improvement: ImprovementKind::Airstrip
                })
            )
            .is_ok(),
            valid
        );
        if valid {
            let s = sim.state();
            assert_eq!(s.units().get(unit).unwrap().charges, 1);
            assert!(s.units().get(unit).unwrap().movement.is_zero());
            assert_eq!(s.board().improvement_owner(plot(x)), Some(A));
            assert_eq!(s.board().owner(plot(x)), (x == 3).then_some(A));
        }
    }
}

#[test]
fn neutral_strip_grants_sight_and_three_slots_across_a_snapshot() {
    let r = stock_rules();
    let (mut sim, planes) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 21);
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
            .unwrap()
            .kind;
        economy::complete_item(
            w,
            home,
            ProductionItem::District {
                kind,
                plot: plot(3),
            },
        );
        w.set_improvement_by(plot(13), ImprovementKind::Airstrip, Some(A));
        std::array::from_fn::<_, 4, _>(|_| train(w, home, UnitKind::Fighter))
    });
    let base = Base::Airstrip(plot(13));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(14)));
    assert!(!view.is_visible(plot(15)));
    for (n, unit) in planes.into_iter().enumerate() {
        let order = Order::Rebase { unit, base };
        assert_eq!(
            c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, order).is_some(),
            n < 3
        );
        assert_eq!(sim.execute(A, Command::Air(order)).is_ok(), n < 3);
    }
    let state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(state.board().outside_improvements(), &[plot(13)]);
    assert_eq!(available_base(r, &state, A, base), None);
    assert_eq!(state.flights().iter().filter(|f| f.base == base).count(), 3);
}

#[test]
fn overrun_neutral_strip_uses_carrier_before_capture_or_loses_the_plane() {
    for carrier in [false, true] {
        let (mut sim, (plane, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            open_turn(w, home);
            found(w, B, 16);
            w.set_war(A, B, true);
            let plane = station(w, B, 6);
            spawn(w, A, UnitKind::Warrior, 6);
            w.set_terrain(plot(8), Terrain::Coast, false);
            (
                plane,
                carrier.then(|| spawn(w, B, UnitKind::AircraftCarrier, 8)),
            )
        });
        assert_eq!(sim.state().board().improvement_owner(plot(6)), Some(B));
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        assert_eq!(s.board().owner(plot(6)), None);
        assert_eq!(s.board().improvement_owner(plot(6)), Some(A));
        assert_eq!(s.flight(plane).map(|f| f.base), ship.map(Base::Carrier));
        if carrier {
            let u = s.units().get(plane).unwrap();
            assert_eq!(u.plot, plot(8));
            assert!(!u.movement.is_zero());
        } else {
            assert!(s.units().get(plane).is_none());
        }
    }
}

#[test]
fn removal_releases_strip_sight_and_aircraft_evacuate_at_activation() {
    let (mut sim, (builder, plane, city)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        open_turn(w, home);
        let away = found(w, B, 16);
        open_turn(w, away);
        w.edit_player(B, |second| {
            second.set_current_tech(Some(TechKind::Rocketry));
            second.set_current_civic(Some(stock_rules().civics.last().unwrap().kind));
        });
        let plane = station(w, A, 7);
        (spawn(w, A, UnitKind::Builder, 7), plane, home)
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RemoveImprovement,
        }),
    )
    .unwrap();
    assert!(sim.state().board().outside_improvements().is_empty());
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
    assert_eq!(
        sim.state().flight(plane).unwrap().base,
        Base::Airstrip(plot(7))
    );
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    assert_eq!(sim.state().flight(plane).unwrap().base, Base::Center(city));
}

#[test]
fn pillaged_strip_uses_first_district_when_the_owner_activates() {
    let (mut sim, (unit, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let own = found(w, A, 2);
        open_turn(w, own);
        let home = found(w, B, 18);
        found(w, B, 11);
        let plane = station(w, B, 7);
        w.patrol(plane, Some(plot(9)));
        w.set_improvement_pillaged(plot(7), true);
        (plane, home)
    });
    assert_eq!(sim.state().flight(unit).unwrap().patrol, Some(plot(9)));
    sim.execute(A, Command::EndTurn).unwrap();
    let f = sim.state().flight(unit).unwrap();
    assert_eq!(f.base, Base::Center(home));
    assert_eq!(f.patrol, None);
    assert_eq!(sim.state().board().improvement_owner(plot(7)), Some(B));
}

#[test]
fn annexing_an_airstrip_moves_foreign_aircraft_and_transfers_builder_sight() {
    let (mut sim, (city, plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let home = found(w, B, 16);
        w.edit_player(A, |player| player.set_gold(50000));
        let plane = station(w, B, 4);
        (city, plane, home)
    });
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(plot(4))
    );
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(4),
        }),
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.board().improvement_owner(plot(4)), Some(A));
    assert_eq!(s.board().owner(plot(4)), Some(A));
    assert!(s.board().outside_improvements().is_empty());
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(plot(4))
    );
    assert_eq!(s.flight(plane).unwrap().base, Base::Center(base));
}

#[test]
fn city_transfer_evacuates_the_lost_airstrip_before_the_owner_changes() {
    let (mut sim, (city, unit, plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        let base = found(w, B, 16);
        w.set_war(A, B, true);
        w.edit_city(city, |c| c.hp = 1);
        let plane = station(w, B, 9);
        (city, spawn(w, A, UnitKind::Infantry, 7), plane, base)
    });
    attack(&mut sim, unit, 8);
    let s = sim.state();
    assert_eq!(s.cities().get(city).unwrap().owner, A);
    assert_eq!(s.board().improvement_owner(plot(9)), Some(A));
    assert_eq!(s.flight(plane).unwrap().base, Base::Center(base));
    assert!(s.units().get(plane).unwrap().movement.is_zero());
}

#[test]
fn war_displaces_the_patrol_without_rebasing_or_charging_movement() {
    for carrier in [false, true] {
        let (mut sim, (plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            found(w, B, 9);
            w.set_met(A, B);
            let (x, base) = if carrier {
                w.set_terrain(plot(4), Terrain::Coast, false);
                (4, Base::Carrier(spawn(w, A, UnitKind::AircraftCarrier, 4)))
            } else {
                (2, Base::Center(home))
            };
            let plane = spawn(w, A, UnitKind::Fighter, x);
            w.base_aircraft(plane, base);
            w.patrol(plane, Some(plot(8)));
            (plane, base)
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        )
        .unwrap();
        let s = sim.state();
        let f = s.flight(plane).unwrap();
        assert_eq!(f.base, base);
        assert_eq!(f.patrol, None);
        let to = s.units().get(plane).unwrap().plot;
        assert_eq!(s.board().geometry().distance(plot(8), to), 1);
        assert_ne!(s.board().owner(to), Some(B));
        let u = s.units().get(plane).unwrap();
        assert_eq!(u.movement, u.movement_start);
    }
}

#[test]
fn a_fighter_deployed_elsewhere_is_not_a_garrison_casualty() {
    let (mut sim, (soldier, plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let home = found(w, B, 8);
        let base = found(w, B, 15);
        let plane = train(w, home, UnitKind::Fighter);
        w.patrol(plane, Some(plot(12)));
        w.set_war(A, B, true);
        w.edit_city(home, |c| c.hp = 1);
        (spawn(w, A, UnitKind::Infantry, 7), plane, base)
    });
    attack(&mut sim, soldier, 8);
    let f = sim.state().flight(plane).unwrap();
    assert_eq!((f.base, f.patrol), (Base::Center(base), None));
}

#[test]
fn annexation_expels_a_deployed_fighter_and_destroys_a_stranded_one() {
    for patrol in [true, false] {
        let (mut sim, (city, plane)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            w.edit_player(A, |player| player.set_gold(50000));
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(CivicKind::EarlyEmpire.index())
            });
            let plane = if patrol {
                let home = found(w, B, 8);
                let plane = spawn(w, B, UnitKind::Fighter, 8);
                w.base_aircraft(plane, Base::Center(home));
                w.patrol(plane, Some(plot(4)));
                plane
            } else {
                spawn(w, B, UnitKind::Settler, 19);
                station(w, B, 4)
            };
            (city, plane)
        });
        sim.execute(
            A,
            Command::City(CityOrder::PurchasePlot {
                city,
                plot: plot(4),
            }),
        )
        .unwrap();
        if patrol {
            assert_eq!(sim.state().flight(plane).unwrap().patrol, None);
            assert_eq!(sim.state().units().get(plane).unwrap().plot, plot(8));
        } else {
            assert!(sim.state().units().get(plane).is_none());
            assert!(sim.state().flight(plane).is_none());
        }
    }
}

#[test]
fn alternative_placement_respects_a_patrol_over_the_only_adjacent_landing() {
    for patrol in [false, true] {
        let (mut sim, (city, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 16);
            w.edit_player(A, |player| player.set_gold(50000));
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(CivicKind::EarlyEmpire.index())
            });
            for p in w.state().board().geometry().neighbors_raw(plot(4)) {
                if p != plot(3) && p != plot(5) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            let plane = spawn(w, A, UnitKind::Fighter, 2);
            w.base_aircraft(plane, Base::Center(city));
            if patrol {
                w.patrol(plane, Some(plot(5)));
            }
            (city, spawn(w, B, UnitKind::Warrior, 4))
        });
        sim.execute(
            A,
            Command::City(CityOrder::PurchasePlot {
                city,
                plot: plot(4),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().units().get(guard).unwrap().plot == plot(5),
            !patrol
        );
    }
}

#[test]
fn a_carrier_recalls_its_child_when_an_annexed_patrol_site_becomes_invalid() {
    let (mut sim, (city, plane, carrier)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 10);
        w.edit_player(A, |player| player.set_gold(50000));
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(CivicKind::EarlyEmpire.index())
        });
        w.set_terrain(plot(6), Terrain::Coast, false);
        let carrier = spawn(w, B, UnitKind::AircraftCarrier, 6);
        let plane = spawn(w, B, UnitKind::Fighter, 6);
        w.base_aircraft(plane, Base::Carrier(carrier));
        w.patrol(plane, Some(plot(4)));
        (city, plane, carrier)
    });
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(4),
        }),
    )
    .unwrap();
    let s = sim.state();
    let f = s.flight(plane).unwrap();
    let u = s.units().get(plane).unwrap();
    assert_eq!((f.base, f.patrol), (Base::Carrier(carrier), None));
    assert_eq!(u.movement, u.movement_start);
}

#[path = "strips/displacement.rs"]
mod displacement;
