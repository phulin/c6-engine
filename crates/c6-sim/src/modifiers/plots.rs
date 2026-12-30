//! Source membership is constant while scoring tiles assigned to one city.
//! Keep the ordinary plot context (no city) for every predicate.
use super::*;

pub(crate) struct PlotSources<'a> {
    city: Option<CityId>,
    rows: [Option<&'a CompiledModifier>; 16],
    len: usize,
}

impl<'a> PlotSources<'a> {
    pub fn new(
        rules: &'a CompiledRules,
        state: &GameState,
        player: PlayerId,
        city: Option<CityId>,
    ) -> Option<Self> {
        let ctx = EvalContext::for_player(player);
        let leader = state.players().get(player).and_then(|p| p.leader);
        let catalog = &rules.modifiers;
        let mut sources = Self {
            city,
            rows: [None; 16],
            len: 0,
        };
        for m in catalog
            .slice(TargetKind::Plot, Channel::YieldFlat)
            .iter()
            .chain(catalog.traits(leader, TargetKind::Plot, Channel::YieldFlat))
        {
            if !source(state, &ctx, city, m.source) {
                continue;
            }
            // Larger or non-additive catalogs use the general evaluator.
            if !matches!(m.def.op, ModifierOp::AddYields(_)) {
                return None;
            }
            *sources.rows.get_mut(sources.len)? = Some(m);
            sources.len += 1;
        }
        Some(sources)
    }

    #[inline]
    pub fn sum(&self, rules: &CompiledRules, state: &GameState, ctx: &EvalContext) -> Yields {
        if ctx.plot.id.and_then(|p| state.board().city_owner(p)) != self.city {
            return sum_yields(rules, state, TargetKind::Plot, Channel::YieldFlat, ctx);
        }
        let mut total = Yields::ZERO;
        for &m in &self.rows[..self.len] {
            let m = m.unwrap();
            if predicate_matches(rules, state, ctx, &m.def.predicate) {
                let ModifierOp::AddYields(y) = m.def.op else {
                    unreachable!()
                };
                total += y;
            }
        }
        total
    }
}

#[inline]
pub(super) fn source(
    state: &GameState,
    ctx: &EvalContext,
    city: Option<CityId>,
    source: ModifierSource,
) -> bool {
    match source {
        ModifierSource::Building(kind) => city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| c.owner == ctx.player && c.has_operating_building(kind)),
        _ => source_is_active(state, ctx, source),
    }
}

pub(super) fn location(state: &GameState, ctx: &EvalContext, pred: &Predicate) -> bool {
    match pred {
        Predicate::CityCapitalDistance(min, max) => ctx.city.get(state).is_some_and(|city| {
            state
                .players()
                .get(city.owner)
                .and_then(|p| state.cities().get(p.capital))
                .is_some_and(|c| {
                    (*min..=*max).contains(&state.board().geometry().distance(city.plot, c.plot))
                })
        }),
        Predicate::CityTerrainCount(t, amount) => ctx.city.get(state).is_some_and(|c| {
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
        Predicate::UnitNearCapital(range) => ctx.unit.get(state).is_some_and(|u| {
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
            UnitId::NONE,
            PlotId::new(78),
            "City".into(),
        );
        w.player_mut(actor).unwrap().set_leader(Some(Leader::Peter));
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
            let city_rows = PlotSources::new(rules, state, actor, Some(city)).unwrap();
            let border_rows = PlotSources::new(rules, state, actor, None).unwrap();
            for i in 0..144 {
                let plot = PlotId::new(i);
                let mut ctx = EvalContext::for_player(actor);
                ctx.plot.id = Some(plot);
                let expected = sum_yields(rules, state, TargetKind::Plot, Channel::YieldFlat, &ctx);
                assert_eq!(city_rows.sum(rules, state, &ctx), expected);
                assert_eq!(border_rows.sum(rules, state, &ctx), expected);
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
