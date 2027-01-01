use super::*;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::economy::{city_yields, plot_yields};
    use crate::state::Board;
    use c6_rules::{Leader, Terrain, stock_rules};

    #[test]
    fn industry_grants_follow_placement_pillage_and_upgrade_without_the_honey_pack() {
        use c6_core::{ImprovementKind, ResourceKind};
        let mut game = GameState::new(
            Board::new(12, 12, false, Terrain::Grassland),
            crate::GameSettings {
                content: c6_rules::Content {
                    monopolies: true,
                    maya_gran_colombia: false,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = game.world_mut(&mut context);
        let owner = w.add_player(
            "Owner".into(),
            PlayerKind::Major,
            c6_core::GovernmentKind::Chiefdom,
        );
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            owner,
            c6_core::UnitId::NONE,
            PlotId::new(78),
            "City".into(),
        );
        let site = PlotId::new(79);
        w.set_resource(site, ResourceKind::Salt);
        let grants = |s: &GameState| {
            let ctx = Evaluation::for_city(s, city);
            let mut merchants = 0;
            ctx.person_points(|class, n, _| {
                if class == c6_rules::GreatPersonClass::Merchant {
                    merchants += n;
                }
            });
            (
                merchants,
                ctx.sum_i32(TargetKind::City, Channel::Housing),
                ctx.city_q8(Channel::GrowthPercent).0,
            )
        };
        let (points, housing, growth) = grants(w.state());
        w.set_improvement(site, ImprovementKind::Industry);
        assert_eq!(grants(w.state()), (points + 1, housing + 3, growth + 51));
        w.set_improvement_pillaged(site, true);
        assert_eq!(grants(w.state()), (points, housing, growth));
        w.set_improvement(site, ImprovementKind::Corporation);
        assert_eq!(grants(w.state()), (points, housing + 6, growth + 102));
    }

    #[test]
    fn plot_sources_match_full_scan_for_city_border_and_changed_ownership() {
        let rules = stock_rules();
        let mut game = GameState::new(
            Board::new(12, 12, false, Terrain::Grassland),
            crate::GameSettings {
                turn_limit: 200,
                content: rules.content,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = game.world_mut(&mut context);
        let actor = w.add_player(
            "Russia".into(),
            PlayerKind::Major,
            c6_core::GovernmentKind::Chiefdom,
        );
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            actor,
            c6_core::UnitId::NONE,
            PlotId::new(78),
            "City".into(),
        );
        w.set_leader(actor, Some(Leader::Peter));
        let grain = PlotId::new(79);
        let border = PlotId::new(2);
        for plot in [grain, border] {
            w.set_resource(plot, c6_core::ResourceKind::Wheat);
            w.set_terrain(plot, Terrain::Tundra, false);
        }
        w.add_city_building(city, c6_core::BuildingKind::WaterMill);
        w.set_city_worked_plots(city, vec![grain]);
        let before = city_yields(w.state(), city);
        for pillaged in [false, true] {
            if pillaged {
                w.set_city_building_pillaged(city, c6_core::BuildingKind::WaterMill, true);
            }
            let state = w.state();
            for i in 0..144 {
                let plot = PlotId::new(i);
                let mut ctx = Evaluation::for_player(state, actor);
                ctx.plot = Some(plot);
                let expected = ctx.sum_yields(TargetKind::Plot, Channel::YieldFlat);
                if plot == grain || plot == border {
                    assert_eq!(expected.faith, 100);
                    assert_eq!(expected.food, 100 * i32::from(plot == grain && !pillaged));
                }
            }
            let jobs = crate::economy::citizens::managed_plots(state, actor, city).unwrap();
            assert!(jobs.iter().any(|j| j.plot == grain));
            for job in jobs.into_iter().filter(|j| j.plot != PlotId::new(78)) {
                assert_eq!(job.yields, plot_yields(state, job.plot, Some(actor)));
            }
        }
        // Pillaging removes the mill’s own food as well as the worked grain bonus.
        assert_eq!(
            before.food - city_yields(w.state(), city).food,
            100 + rules.building(c6_core::BuildingKind::WaterMill).yields.food
        );
    }
}
