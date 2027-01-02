use super::*;
use c6_core::{CivicKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{GreatPersonClass, Leader};
use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
use c6_sim::state::ProductionItem;

fn army() -> (UnitKind, UnitKind, c6_core::BuildingKind) {
    let r = stock_rules();
    let l = r.leader(Some(Leader::Alexander)).unwrap();
    (
        l.unit(UnitKind::Swordsman),
        l.unit(UnitKind::Horseman),
        l.building(c6_core::BuildingKind::Barracks),
    )
}
fn macedon(w: &mut WorldMut<'_>, owner: PlayerId) {
    let (infantry, cavalry, barracks) = army();
    w.set_leader(owner, Some(Leader::Alexander));
    w.grant_unique_unit_index(owner, infantry.index());
    w.grant_unique_unit_index(owner, cavalry.index());
    w.set_unique_building_index(owner, barracks.index(), true);
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::DistrictKind, p: PlotId) {
    economy::complete_item(w, city, ProductionItem::District { kind, plot: p });
}
#[test]
fn hellenistic_fusion_draws_independently_and_wonder_capture_heals_before_disposition() {
    for (opponent, wonder) in [
        (PlayerKind::Major, true),
        (PlayerKind::Major, false),
        (PlayerKind::FreeCities, true),
    ] {
        let (mut sim, (unit, guard, city)) = scenario(&[PlayerKind::Major, opponent], |w| {
            macedon(w, A);
            found(w, A, 2);
            let city = found(w, B, 8);
            for (kind, p) in [
                (DistrictKind::HolySite, plot(9)),
                (DistrictKind::Campus, PlotId::new(56)),
                (DistrictKind::Encampment, PlotId::new(57)),
                (DistrictKind::TheaterSquare, PlotId::new(104)),
            ] {
                district(w, city, kind, p);
            }
            if wonder {
                w.complete_wonder(c6_core::WonderKind::Pyramids, city, PlotId::new(105));
            }
            w.set_city_hp(city, 1);
            w.set_war(A, B, true);
            let guard = spawn(w, A, UnitKind::Warrior, 3);
            w.set_unit_hp(guard, 31);
            (spawn(w, A, army().0, 7), guard, city)
        });
        let count = |s: &GameState| {
            let p = s.players().get(A).unwrap();
            (
                p.tech_boosts.iter_ones().count(),
                p.civic_boosts.iter_ones().count(),
            )
        };
        let before = count(sim.state());
        attack(&mut sim, unit, 8);
        let s = sim.state();
        assert_eq!(s.cities().get(city).unwrap().owner, A);
        let n = if opponent == PlayerKind::Major { 2 } else { 0 };
        // Reconstructing the transferred districts and wonder fires the
        // ordinary boosts before Macedon's independent draws.
        let p = s.players().get(A).unwrap();
        assert!(p.tech_boosts.contains(TechKind::Mathematics.index()));
        assert!(p.civic_boosts.contains(CivicKind::StateWorkforce.index()));
        assert!(p.civic_boosts.contains(CivicKind::MilitaryTraining.index()));
        assert_eq!(
            p.civic_boosts.contains(CivicKind::DramaAndPoetry.index()),
            wonder
        );
        assert_eq!(
            count(s),
            (before.0 + 1 + n, before.1 + 2 + usize::from(wonder) + n)
        );
        assert_eq!(
            s.units().get(guard).unwrap().hp,
            if n > 0 && wonder { 100 } else { 31 }
        );
        assert_eq!(s.diplomacy().get(A, B).weariness, 0);
    }
}

#[test]
fn hypaspist_faces_districts_and_gains_extra_support_after_military_tradition() {
    for tradition in [false, true] {
        let (sim, (infantry, city)) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            if tradition {
                w.grant_civic(A, CivicKind::MilitaryTradition);
            }
            let city = found(w, B, 8);
            spawn(w, A, UnitKind::Warrior, 6);
            (spawn(w, A, army().0, 7), city)
        });
        let strength = |attacking, target, x, y| {
            evaluate_unit_strength(
                sim.state(),
                infantry,
                attacking,
                AttackMode::Melee,
                target,
                plot(x),
                plot(y),
            )
        };
        assert_eq!(
            strength(true, Some(CombatTarget::City(city)), 7, 8) - strength(true, None, 7, 8),
            5
        );
        // Windows 72, turn 155. The city firing on the Hypaspist is a district.
        assert_eq!(
            evaluate_unit_strength(
                sim.state(),
                infantry,
                false,
                AttackMode::Ranged,
                Some(CombatTarget::City(city)),
                plot(8),
                plot(7),
            ),
            43
        );
        assert_eq!(
            strength(false, None, 8, 7),
            38 + if tradition { 3 } else { 0 }
        );
    }
}

#[test]
fn hetairoi_check_generals_around_the_battle_plot_and_award_points_for_kills() {
    for (general, x, bonus) in [(A, 5, 0), (A, 6, 0), (A, 7, 5), (B, 8, 0)] {
        let (mut sim, cavalry) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            spawn(w, general, UnitKind::GreatGeneral, x);
            let victim = spawn(w, B, UnitKind::Warrior, 8);
            w.set_unit_hp(victim, 1);
            spawn(w, A, army().1, 7)
        });
        assert_eq!(
            evaluate_unit_strength(
                sim.state(),
                cavalry,
                true,
                AttackMode::Melee,
                None,
                plot(7),
                plot(8)
            ),
            36 + bonus
        );
        attack(&mut sim, cavalry, 8);
        assert_eq!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .person_points(GreatPersonClass::General),
            500
        );
    }
}

#[test]
fn basilikoi_separates_training_from_completion_science_and_grants_a_free_promotion() {
    let (infantry, cavalry, b) = army();
    for (kind, purchase, pillaged, science, xp) in [
        (infantry, false, false, 2500, 25),
        (cavalry, false, false, 2500, 25),
        (cavalry, true, false, 0, 25),
        (cavalry, false, true, 2500, 0),
        (UnitKind::Builder, false, false, 0, 0),
        (UnitKind::Scout, false, false, 750, 0),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            let city = found(w, A, 2);
            found(w, B, 18);
            district(w, city, DistrictKind::Encampment, plot(3));
            w.add_city_building(city, b);
            if pillaged {
                w.pillage_building(city, b);
            }
            w.grant_tech(A, TechKind::BronzeWorking);
            w.grant_tech(A, TechKind::IronWorking);
            w.grant_tech(A, TechKind::HorsebackRiding);
            w.set_strategic_stock(A, ResourceKind::Horses, 20);
            w.set_strategic_stock(A, ResourceKind::Iron, 20);
            w.set_gold(A, 100000);
            city
        });
        let item = ProductionItem::Unit(kind);
        let items = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .collect::<Vec<_>>();
        assert!(!items.contains(&ProductionItem::Unit(UnitKind::Horseman)));
        assert!(!items.contains(&ProductionItem::Unit(UnitKind::Swordsman)));
        assert!(items.contains(&item));
        sim.execute(
            A,
            Command::City(if purchase {
                CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item,
                }
            } else {
                CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                }
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        if !purchase {
            assert_eq!(
                economy::credit_production(
                    &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
                    city,
                    10000
                ),
                Some(item)
            );
        }
        let state: GameState =
            serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let (id, u) = state.units().iter().find(|(_, u)| u.kind == kind).unwrap();
        assert_eq!(u.can_promote(), kind == cavalry);
        assert_eq!(state.players().get(A).unwrap().science_overflow, science);
        assert_eq!(state.unit_grants(id).training.xp_bonus(), xp);
    }
}
