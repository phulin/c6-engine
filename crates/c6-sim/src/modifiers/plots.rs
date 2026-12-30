use super::*;
pub(super) fn location(eval: Evaluation<'_, '_>, pred: &Predicate) -> bool {
    let state = eval.state;
    match pred {
        Predicate::CityCapitalDistance(min, max) => eval.city.is_some_and(|city| {
            state
                .players()
                .get(city.owner)
                .and_then(|p| state.cities().get(p.capital))
                .is_some_and(|c| {
                    (*min..=*max).contains(&state.board().geometry().distance(city.plot, c.plot))
                })
        }),
        Predicate::CityTerrainCount(t, amount) => eval.city.is_some_and(|c| {
            // XP2 starts the count at one, then visits the center and three
            // rings. Other cities' tiles qualify when they have the same owner.
            let b = state.board();
            let needed = usize::from(amount.saturating_sub(1));
            b.geometry()
                .neighborhood(c.plot, 3)
                .filter(|&p| b.owner(p) == Some(c.owner) && b.terrain(p) == *t)
                .take(needed)
                .count()
                == needed
        }),
        // PlotNearCapital evaluates the ability holder, even when firing at a distant plot.
        Predicate::UnitNearCapital(range) => eval.unit.is_some_and(|u| {
            state
                .players()
                .get(u.owner)
                .and_then(|p| state.cities().get(p.capital))
                .is_some_and(|c| state.board().geometry().distance(u.plot, c.plot) <= *range)
        }),
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::economy::{city_yields, plot_yields};
    use crate::state::{Board, Player};
    use c6_rules::{Leader, Terrain, stock_rules};

    #[test]
    fn plot_sources_match_full_scan_for_city_border_and_changed_ownership() {
        let rules = stock_rules();
        let mut game = GameState::new(
            1,
            1,
            200,
            Board::new(12, 12, false, Terrain::Grassland),
            rules.wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = game.world_mut(&mut context);
        let actor = w.add_player(Player::new(
            PlayerId::NONE,
            "Russia".into(),
            PlayerKind::Major,
            144,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            actor,
            c6_core::UnitId::NONE,
            PlotId::new(78),
            "City".into(),
        );
        w.edit_player_facts(actor, |facts| facts.leader = Some(Leader::Peter));
        let grain = PlotId::new(79);
        let border = PlotId::new(2);
        for plot in [grain, border] {
            w.set_resource(plot, c6_core::ResourceKind::Wheat);
            w.set_terrain(plot, Terrain::Tundra, false);
        }
        w.add_city_building(city, c6_core::BuildingKind::WaterMill);
        w.edit_city(city, |c| c.worked_plots = vec![grain]);
        let before = city_yields(rules, w.state(), city);
        for pillaged in [false, true] {
            if pillaged {
                w.edit_city(city, |c| {
                    c.pillaged_buildings
                        .insert(c6_core::BuildingKind::WaterMill.index());
                });
            }
            let state = w.state();
            for i in 0..144 {
                let plot = PlotId::new(i);
                let mut ctx = Evaluation::for_player(rules, state, actor);
                ctx.plot = Some(plot);
                let expected = ctx.sum_yields(TargetKind::Plot, Channel::YieldFlat);
                if plot == grain || plot == border {
                    assert_eq!(expected.faith, 100);
                    assert_eq!(expected.food, 100 * i32::from(plot == grain && !pillaged));
                }
            }
            let jobs = crate::economy::citizens::managed_plots(rules, state, actor, city).unwrap();
            assert!(jobs.iter().any(|j| j.plot == grain));
            for job in jobs.into_iter().filter(|j| j.plot != PlotId::new(78)) {
                assert_eq!(job.yields, plot_yields(rules, state, job.plot, Some(actor)));
            }
        }
        // Pillaging removes the mill’s own food as well as the worked grain bonus.
        assert_eq!(
            before.food - city_yields(rules, w.state(), city).food,
            100 + rules.building(c6_core::BuildingKind::WaterMill).yields.food
        );
    }
}
