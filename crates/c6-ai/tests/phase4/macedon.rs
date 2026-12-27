use super::*;
use c6_rules::{GreatPersonClass, Leader};
use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
use c6_state::ProductionItem;

fn army() -> (UnitKind, UnitKind, c6_core::BuildingKind) {
    let (r, i) = stock_rules();
    let l = r.leader(Some(Leader::Alexander)).unwrap();
    (
        l.unit(i.swordsman),
        l.unit(i.horseman),
        l.building(i.barracks),
    )
}
fn macedon(w: &mut WorldMut<'_>, owner: PlayerId) {
    let (infantry, cavalry, barracks) = army();
    let mut p = w.player_mut(owner).unwrap();
    p.set_leader(Some(Leader::Alexander));
    p.unique_units_mut().insert(infantry.index());
    p.unique_units_mut().insert(cavalry.index());
    p.unique_buildings_mut().insert(barracks.index());
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::DistrictKind, p: PlotId) {
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        stock_rules().0,
        w,
        &rt,
        city,
        ProductionItem::District { kind, plot: p },
    );
}
#[test]
fn hellenistic_fusion_draws_independently_and_wonder_capture_heals_before_disposition() {
    let (_, i) = stock_rules();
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
                (i.holy_site, plot(9)),
                (i.campus, PlotId::new(56)),
                (i.encampment, PlotId::new(57)),
                (i.theater_square, PlotId::new(104)),
            ] {
                district(w, city, kind, p);
            }
            if wonder {
                w.complete_wonder(i.pyramids, city, PlotId::new(105));
            }
            w.edit_city(city, |c| c.hp = 1);
            w.set_war(A, B, true);
            let guard = spawn(w, A, i.warrior, 3);
            w.edit_unit(guard, |u| u.hp = 31);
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
        assert!(p.tech_boosts.contains(i.mathematics.index()));
        assert!(p.civic_boosts.contains(i.c_state_workforce.index()));
        assert!(p.civic_boosts.contains(i.c_military_training.index()));
        assert_eq!(
            p.civic_boosts.contains(i.c_drama_and_poetry.index()),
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
fn hypaspist_attacks_districts_and_gains_extra_support_after_military_tradition() {
    let (r, i) = stock_rules();
    for tradition in [false, true] {
        let (sim, (infantry, city)) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            if tradition {
                w.player_mut(A)
                    .unwrap()
                    .insert_civic(i.c_military_tradition);
            }
            let city = found(w, B, 8);
            spawn(w, A, i.warrior, 6);
            (spawn(w, A, army().0, 7), city)
        });
        let strength = |attacking, target, x, y| {
            evaluate_unit_strength(
                r,
                sim.state(),
                sim.runtime(),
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
        assert_eq!(
            strength(false, None, 8, 7),
            38 + if tradition { 3 } else { 0 }
        );
    }
}

#[test]
fn hetairoi_require_a_friendly_general_within_one_and_award_points_for_kills() {
    let (r, i) = stock_rules();
    for (general, x, bonus) in [(A, 5, 0), (A, 6, 5), (A, 7, 5), (B, 8, 0)] {
        let (mut sim, cavalry) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            spawn(w, general, i.great_general, x);
            let victim = spawn(w, B, i.warrior, 8);
            w.edit_unit(victim, |u| u.hp = 1);
            spawn(w, A, army().1, 7)
        });
        assert_eq!(
            evaluate_unit_strength(
                r,
                sim.state(),
                sim.runtime(),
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
    let (r, i) = stock_rules();
    let (infantry, cavalry, b) = army();
    for (kind, purchase, pillaged, science, xp) in [
        (infantry, false, false, 2500, 25),
        (cavalry, false, false, 2500, 25),
        (cavalry, true, false, 0, 25),
        (cavalry, false, true, 0, 0),
        (i.builder, false, false, 0, 0),
        (i.scout, false, false, 750, 0),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            macedon(w, A);
            let city = found(w, A, 2);
            found(w, B, 18);
            district(w, city, i.encampment, plot(3));
            w.add_city_building(city, b);
            if pillaged {
                w.pillage_building(city, b);
            }
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(i.bronze_working);
            p.insert_tech(i.iron_working);
            p.insert_tech(i.horseback_riding);
            p.strategic_stock_mut()[i.horses.index()] = 20;
            p.strategic_stock_mut()[i.iron.index()] = 20;
            p.set_gold(100000);
            city
        });
        let item = ProductionItem::Unit(kind);
        let items = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .producible_items(city);
        assert!(!items.contains(&ProductionItem::Unit(i.horseman)));
        assert!(!items.contains(&ProductionItem::Unit(i.swordsman)));
        assert!(items.contains(&item));
        sim.execute(
            A,
            Command::City(if purchase {
                CityOrder::PurchaseGold { city, item }
            } else {
                CityOrder::SetProduction { city, item }
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        if !purchase {
            assert_eq!(
                economy::credit_production(
                    r,
                    &mut state.world_mut(&mut DeltaLog::new()),
                    sim.runtime(),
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
