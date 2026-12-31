use super::*;
use c6_core::ImprovementKind as I;
use c6_rules::{Alliance, Era, Leader};

#[test]
fn mountain_jobs_and_terrace_adjacency_update_on_placement() {
    scenario(&[PlayerKind::Major], |w| {
        let r = w.rules();
        w.set_leader(A, Some(Leader::Pachacuti));
        let city = found(w, A, 5);
        w.set_terrain(plot(6), Terrain::Mountain, false);
        w.set_terrain(plot(7), Terrain::Grassland, true);
        w.claim_plot_for_city(city, plot(7));
        let jobs = economy::citizens::managed_plots(r, w.state(), A, city).unwrap();
        assert_eq!(
            jobs.iter()
                .find(|j| j.plot == plot(6))
                .unwrap()
                .yields
                .production,
            200
        );
        assert!(
            economy::construction::improvement_site(r, w.state(), A, plot(7), I::TerraceFarm)
                .is_ok()
        );
        w.set_improvement(plot(7), I::TerraceFarm);
        assert_eq!(
            economy::plot_yields(r, w.state(), plot(7), Some(A)).food,
            400
        );
        for k in [I::TerraceFarm, I::Stepwell] {
            assert_eq!(r.improvement(k).housing_hundredths, 100);
            assert_eq!(r.improvement(k).yields.food, 100);
        }
        assert!(r.improvement(I::Stepwell).prevents_drought);
    });
}

#[test]
fn laurier_discounts_after_cards_and_doubles_extraction() {
    scenario(&[PlayerKind::Major], |w| {
        let r = w.rules();
        w.set_leader(A, Some(Leader::Laurier));
        let c = found(w, A, 5);
        w.set_terrain(plot(7), Terrain::Snow, true);
        assert_eq!(
            economy::plot_purchase_cost(r, w.state(), A, c, plot(7)),
            Some(2500)
        );
        w.set_active_policies(A, vec![PolicyKind::LandSurveyors]);
        assert_eq!(
            economy::plot_purchase_cost(r, w.state(), A, c, plot(7)),
            Some(2000)
        );
        w.set_terrain(plot(6), Terrain::Tundra, true);
        w.set_resource(plot(6), ResourceKind::Iron);
        w.grant_tech(A, TechKind::BronzeWorking);
        w.set_improvement(plot(6), I::Mine);
        economy::collect_strategic_resources(w, A);
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_stock[ResourceKind::Iron.index()],
            4
        );
        w.set_terrain(plot(6), Terrain::Snow, true);
        let hills = economy::plot_yields(r, w.state(), plot(6), Some(A));
        w.set_terrain(plot(6), Terrain::Snow, false);
        let flat = economy::plot_yields(r, w.state(), plot(6), Some(A));
        assert_eq!(hills.production - flat.production, 200);
    });
}

#[test]
fn strength_uses_enacted_cards_remaining_movement_levies_and_alliances() {
    scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
        ],
        |w| {
            let strength = |w: &WorldMut<'_>, u, x| {
                c6_sim::combat::evaluate_unit_strength(
                    w.as_world(),
                    u,
                    true,
                    AttackMode::Melee,
                    None,
                    plot(x),
                    plot(x + 1),
                )
            };
            let warrior = spawn(w, A, UnitKind::Warrior, 3);
            w.set_leader(A, Some(Leader::Gorgo));
            w.set_active_policies(A, vec![PolicyKind::Agoge]);
            assert_eq!(strength(w, warrior, 3), 21);
            let carolean = spawn(w, B, UnitKind::SwedenCarolean, 8);
            assert_eq!(strength(w, carolean, 8), 64);
            w.set_unit_movement(carolean, MovementPoints::ONE);
            assert_eq!(strength(w, carolean, 8), 58);
            let army = spawn(w, C, UnitKind::HungaryBlackArmy, 12);
            let levy = spawn(w, C, UnitKind::Warrior, 11);
            assert_eq!(strength(w, army, 12), 49);
            w.add_levy(c6_sim::state::diplomacy::Levy {
                city_state: PlayerId::new(3),
                commander: C,
                counter_active: true,
                expires: 30,
                units: vec![levy],
            });
            assert_eq!(strength(w, army, 12), 52);
            let huszar = spawn(w, C, UnitKind::HungaryHuszar, 18);
            pacts::agreement(w, C, A, Some(Alliance::Cultural));
            pacts::agreement(w, C, B, Some(Alliance::Economic));
            assert_eq!(strength(w, huszar, 18), 71);
        },
    );
}

#[test]
fn scalar_research_is_distinct_from_available_choices_and_paths() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 5);
        found(w, B, 18);
        w.set_era(A, Era::Classical);
        w.grant_tech(A, TechKind::Mining);
        c6_sim::progression::activate_era(w, A);
        assert_eq!(w.state().players().get(A).unwrap().era, Era::Ancient);
        assert!(c6_sim::progression::boost_civic(
            w,
            A,
            CivicKind::CulturalHegemony
        ));
        let p = w.state().players().get(A).unwrap();
        assert!(p.civic_boosts.contains(CivicKind::CulturalHegemony.index()));
        assert_eq!(
            p.civic_progress_precise(CivicKind::CulturalHegemony.index()),
            0
        );
    });
    let tech = TechKind::Writing;
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_available_techs()
            .any(|k| k == tech)
    );
    assert!(
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::QueueTech {
                selection: c6_sim::ResearchSelection::Path(vec![tech]),
                mode: c6_sim::ResearchMode::Exclusive
            })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::ChooseTech { tech }),
    )
    .unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().current_tech,
        Some(tech)
    );
}

#[test]
fn occupation_reopens_an_incident_cancelled_at_exactly_zero() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let city = found(w, B, 18);
        found(w, B, 10);
        w.set_met(A, B);
        w.transfer_city(city, A);
        w.add_grievances(A, B, 5);
        w.add_grievances(B, A, 5);
        let net = |w: &WorldMut<'_>| {
            w.state().diplomacy().get(A, B).grievances - w.state().diplomacy().get(B, A).grievances
        };
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 3);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 0);
        c6_sim::diplomacy::decay_grievances(w);
        assert_eq!(net(w), 0);
    });
}
