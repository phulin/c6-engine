use super::*;
use c6_core::{Direction, Yields};
use c6_rules::Feature;
use c6_sim::economy::citizens::ManagedPlot;
use c6_state::{CitizenFocus as Focus, ProductionItem, YieldMask};

fn manage(city: CityId, plot: PlotId) -> Command {
    Command::City(CityOrder::ManageCitizen { city, plot })
}
fn focus(city: CityId, focus: Focus) -> Command {
    Command::City(CityOrder::SetCitizenFocus { city, focus })
}
fn job(sim: &Simulator, city: CityId, plot: PlotId) -> Option<ManagedPlot> {
    PlayerView::from_simulator(sim, A)
        .unwrap()
        .managed_plots(city)?
        .into_iter()
        .find(|job| job.plot == plot)
}
fn campus(w: &mut WorldMut<'_>, population: u16, slots: usize) -> CityId {
    let (r, ids) = stock_rules();
    let city = found(w, A, 3);
    found(w, B, 18);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        w,
        &rt,
        city,
        ProductionItem::District {
            kind: ids.campus,
            plot: plot(4),
        },
    );
    w.edit_city(city, |c| {
        c.population = population;
        c.food_stored = 1000;
    });
    for building in [ids.library, ids.university, ids.research_lab]
        .into_iter()
        .take(slots)
    {
        w.add_city_building(city, building);
    }
    economy::reassign_citizens(r, w, city);
    city
}

#[test]
fn campus_slots_come_from_buildings_and_each_specialist_earns_the_lab_bonus() {
    let (r, _) = stock_rules();
    for slots in 0..=3 {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| campus(w, 3, slots));
        let p = plot(4);
        if slots == 0 {
            assert_eq!(job(&sim, city, p), None);
            assert!(sim.execute(A, manage(city, p)).is_err());
            continue;
        }
        let per = if slots == 3 { 300 } else { 200 };
        let first = job(&sim, city, p).unwrap();
        assert_eq!(first.capacity, slots as u8);
        assert_eq!(
            first.yields,
            Yields {
                science: per,
                ..Yields::ZERO
            }
        );
        for n in 1..=slots {
            assert_eq!(
                PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .next_citizen_lock(city, p),
                Some(n as u8)
            );
            sim.execute(A, manage(city, p)).unwrap();
            assert_eq!(job(&sim, city, p).unwrap().locked, n as u8);
        }
        assert_eq!(job(&sim, city, p).unwrap().workers, slots as u8);
        let mut vacant = sim.snapshot();
        vacant.world_mut(&mut DeltaLog::new()).edit_city(city, |c| {
            c.locked_plots.clear();
            c.worked_plots.retain(|&tile| tile != p);
        });
        let (_, pct) = economy::amenity_modifiers(economy::city_net_amenities(r, &vacant, city));
        assert_eq!(
            economy::city_yields(r, sim.state(), city).science
                - economy::city_yields(r, &vacant, city).science,
            slots as i32 * per * (100 + pct) / 100
        );
        let data = serde_json::to_vec(sim.state()).unwrap();
        let mut restored = Simulator::from_snapshot(serde_json::from_slice(&data).unwrap())
            .with_runtime_verification(true);
        assert_eq!(job(&restored, city, p), job(&sim, city, p));
        restored.execute(A, manage(city, p)).unwrap();
        assert_eq!(job(&restored, city, p).unwrap().locked, 0);
    }
}

#[test]
fn lock_cycle_respects_population_and_other_locked_plots_and_rejects_foreign_commands() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| campus(w, 2, 3));
    let other = sim.state().players().get(B).unwrap().capital;
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.managed_plots(other).is_none());
    assert_eq!(
        job(&sim, city, plot(3)).map(|j| (j.capacity, j.workers, j.locked)),
        Some((0, 1, 0))
    );
    let before = sim.snapshot();
    for op in [
        manage(city, plot(3)),
        manage(city, plot(7)),
        manage(city, PlotId::NONE),
        manage(other, plot(17)),
        focus(other, Focus::Food),
    ] {
        assert!(sim.execute(A, op).is_err());
        assert_eq!(sim.state(), &before);
    }
    sim.execute(A, manage(city, plot(2))).unwrap();
    sim.execute(A, manage(city, plot(4))).unwrap();
    let above = sim
        .state()
        .board()
        .geometry()
        .neighbor(plot(3), Direction::NorthEast)
        .unwrap();
    assert!(sim.execute(A, manage(city, above)).is_err());
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .next_citizen_lock(city, plot(4)),
        Some(0)
    );
    sim.execute(A, manage(city, plot(4))).unwrap();
    assert_eq!(job(&sim, city, plot(2)).unwrap().locked, 1);
    assert_eq!(job(&sim, city, plot(4)).unwrap().locked, 0);
    sim.execute(A, manage(city, plot(2))).unwrap();
    for n in [1, 2, 0] {
        sim.execute(A, manage(city, plot(4))).unwrap();
        assert_eq!(job(&sim, city, plot(4)).unwrap().locked, n);
    }
}

#[test]
fn lost_slots_and_population_release_locks_and_repair_restores_specialist_capacity() {
    let (r, ids) = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| campus(w, 3, 3));
    for _ in 0..3 {
        sim.execute(A, manage(city, plot(4))).unwrap();
    }
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let district = w.state().board().district(plot(4)).unwrap();
    w.pillage_building(city, ids.research_lab);
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(r, &mut w, &rt, city);
    let jobs = economy::citizens::managed_plots(r, w.state(), A, city).unwrap();
    let lab = jobs.iter().find(|j| j.plot == plot(4)).unwrap();
    assert_eq!((lab.capacity, lab.locked, lab.workers), (2, 2, 2));
    assert_eq!(lab.yields.science, 300);
    w.edit_city(city, |c| c.population = 1);
    economy::reassign_citizens(r, &mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().locked_plots,
        [plot(4)]
    );
    w.edit_district(district, |d| d.pillaged = true);
    economy::reassign_citizens(r, &mut w, city);
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .locked_plots
            .is_empty()
    );
    assert_eq!(
        economy::citizens::next_lock(r, w.state(), A, city, plot(4)),
        None
    );
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::RepairDistrict(district),
    );
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::RepairBuilding(ids.research_lab),
    );
    let mut restored = Simulator::from_snapshot(state).with_runtime_verification(true);
    restored.execute(A, focus(city, Focus::Science)).unwrap();
    let lab = job(&restored, city, plot(4)).unwrap();
    assert_eq!((lab.capacity, lab.locked, lab.workers), (3, 0, 1));
}

#[test]
fn independent_yield_masks_and_city_ring_order_control_assignments() {
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| campus(w, 1, 1));
    let first = sim
        .state()
        .board()
        .geometry()
        .neighbor(plot(3), Direction::NorthEast)
        .unwrap();
    assert_eq!(
        sim.state().cities().get(city).unwrap().worked_plots,
        [first]
    );
    let mut favored = YieldMask {
        science: true,
        ..YieldMask::default()
    };
    sim.execute(A, focus(city, Focus::Science)).unwrap();
    assert_eq!(job(&sim, city, plot(4)).unwrap().workers, 1);
    favored.food = true;
    let disfavored = YieldMask {
        science: true,
        ..YieldMask::default()
    };
    sim.execute(
        A,
        focus(
            city,
            Focus::Custom {
                favored,
                disfavored,
            },
        ),
    )
    .unwrap();
    assert_eq!(job(&sim, city, first).unwrap().workers, 1);
    sim.execute(A, manage(city, first)).unwrap();
    sim.execute(A, focus(city, Focus::Science)).unwrap();
    assert_eq!(job(&sim, city, first).unwrap().locked, 1);
    sim.execute(A, manage(city, first)).unwrap();
    assert_eq!(job(&sim, city, plot(4)).unwrap().workers, 1);
}

#[test]
fn assignment_refreshes_each_activation_and_ignores_empty_or_impassable_plots() {
    let (r, ids) = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        w.set_terrain(plot(2), Terrain::Desert, false);
        w.set_terrain(plot(4), Terrain::Mountain, false);
        city
    });
    assert_eq!(job(&sim, city, plot(2)), None);
    assert_eq!(job(&sim, city, plot(4)), None);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_terrain(plot(2), Terrain::Grassland, true);
    w.set_feature(plot(2), Feature::Woods);
    w.set_improvement(plot(2), ids.lumber_mill);
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(r, &mut w, &rt, city);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.population, 1);
    assert_eq!(c.worked_plots, [plot(2)]);
}

#[test]
fn unique_district_and_building_keep_slots_without_a_free_base_worker() {
    let (r, ids) = stock_rules();
    let lavra = r.districts.iter().find(|d| d.key == "lavra").unwrap().kind;
    let church = r
        .buildings
        .iter()
        .find(|b| b.key == "stave_church")
        .unwrap()
        .kind;
    let cathedral = r
        .buildings
        .iter()
        .find(|b| b.key == "cathedral")
        .unwrap()
        .kind;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind: lavra,
                plot: plot(4),
            },
        );
        for b in [ids.shrine, church, cathedral] {
            w.add_city_building(city, b);
        }
        city
    });
    sim.execute(A, focus(city, Focus::Faith)).unwrap();
    let p = job(&sim, city, plot(4)).unwrap();
    assert_eq!((p.capacity, p.workers, p.yields.faith), (3, 1, 300));
}

#[test]
fn specialist_rows_follow_unique_buildings_across_ethiopia_indices() {
    for ethiopia in [false, true] {
        let (r, _) =
            c6_rules::catalog::build_stock_rules_with_content(c6_rules::Content { ethiopia });
        assert!(r.districts.iter().all(|d| d.citizen_slots == 0));
        assert_eq!(
            r.buildings
                .iter()
                .filter(|b| b.citizen_yields != Yields::ZERO)
                .count(),
            18
        );
        assert_eq!(
            r.buildings.iter().filter(|b| b.citizen_slots == 1).count(),
            43
        );
        for key in [
            "basilikoi_paides",
            "sukiennice",
            "grand_bazaar",
            "film_studio",
            "electronics_factory",
        ] {
            let row = r.buildings.iter().find(|b| b.key == key).unwrap();
            assert_eq!(row.citizen_slots, 1);
            let base = r.building(row.replaces.unwrap());
            assert_eq!(
                (base.citizen_slots, base.citizen_yields),
                (row.citizen_slots, row.citizen_yields)
            );
        }
    }
}
