//! Completion signals precede the next tree evaluation. The active bids
//! carry their original first prerequisite through the completion. A fresh
//! tree would replace it with a newly unlocked node and change the vote.
use super::*;
use c6_sim::{ResearchMode, ResearchSelection};
/// Research::InitializeLists omits off-turn analysis for barbarians.
/// QueueNextTech falls back independently for every OnTechAdded. All
/// choices are exclusive, so only the surviving front reaches CreateCamps.
pub(in crate::npc) fn barbarian(
    v: &PlayerView<'_>,
    rng: &mut c6_sim::DecisionDraws,
) -> ProgressionOrder {
    let mut selected = None;
    let mut choices = Vec::new();
    for report in &v.player().research_reports {
        choices.clear();
        choices.extend(v.rules().techs.iter().filter(|d| {
            v.technology_node(d.kind)
                .is_some_and(|n| n.available(report.known, false))
        }));
        choices.sort_unstable_by_key(|d| d.collection_index);
        if !choices.is_empty() {
            selected = Some(choices[rng.draw_index(choices.len())].kind);
        }
    }
    ProgressionOrder::QueueTech {
        selection: ResearchSelection::Path(
            selected
                .filter(|&t| !v.player().has_tech(t))
                .into_iter()
                .collect(),
        ),
        mode: ResearchMode::Exclusive,
    }
}

impl MinorSeat {
    pub(in crate::npc) fn retry_research(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
    ) -> Option<ProgressionOrder> {
        if v.player().current_tech.is_some()
            || v.player().kind == c6_sim::state::PlayerKind::Barbarian
        {
            return None;
        }
        let rows = self
            .pending_research
            .as_ref()
            .or(v.player().research_ballot.as_ref())
            .map_or(&[][..], |b| b.techs.as_slice());
        let mut legal = v.iter_available_techs().collect::<Vec<_>>();
        legal.sort_by_key(|&t| v.rules().tech(t).collection_index);
        let result = self.queue_tech(v, rng, best(rows, true), legal);
        if self.pending_research.is_none()
            && self.research_target != v.player().research_ballot.as_ref().and_then(|b| b.target)
        {
            self.pending_research = v.player().research_ballot.clone();
        }
        result
    }

    pub(super) fn queue_tech(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        candidate: Option<Entry>,
        mut legal: Vec<TechKind>,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        let known = p.techs;
        let tech = if let Some(e) =
            candidate.filter(|e| e.turns > 0 && legal.contains(&v.rules().techs[e.next].kind))
        {
            self.research_target = Some(v.rules().techs[e.id].kind);
            v.rules().techs[e.next].kind
        } else if self
            .research_target
            .is_none_or(|t| known.contains(t.index()))
        {
            legal.retain(|&t| !known.contains(t.index()));
            if legal.is_empty() {
                return None;
            }
            self.research_target = None;
            legal[rng.draw_index(legal.len())]
        } else {
            return None;
        };
        (p.current_tech != Some(tech) || p.tech_queue().nth(1).is_some())
            .then_some(ProgressionOrder::ChooseTech { tech })
    }
    pub(super) fn queue_civic(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        candidate: Option<Entry>,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        let known = p.civics;
        let mut legal = v
            .rules()
            .civics
            .iter()
            .filter(|d| {
                v.civic_node(d.kind)
                    .is_some_and(|n| n.available(known, d.repeatable))
            })
            .map(|d| d.kind)
            .collect::<Vec<_>>();
        let civic =
            if let Some(e) = candidate.filter(|e| legal.contains(&v.rules().civics[e.next].kind)) {
                v.rules().civics[e.next].kind
            } else {
                legal.retain(|&c| !known.contains(c.index()));
                if legal.is_empty() {
                    return None;
                }
                legal.sort_by_key(|&c| v.rules().civic(c).collection_index);
                legal[rng.draw_index(legal.len())]
            };
        Some(ProgressionOrder::ChooseCivic { civic })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npc::NpcDriver;
    use c6_core::{PlayerId, PlotId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::state::{Board, GameState, PlayerKind};
    use c6_sim::{Command, Simulator, lifecycle};

    mod barbarian_opening;
    mod chains;

    fn minor() -> (Simulator, PlayerId) {
        let r = stock_rules();
        let mut s = GameState::new(
            Board::new(12, 12, false, Terrain::Grassland),
            c6_sim::GameSettings {
                turn_limit: 200,
                content: r.content,
                ..Default::default()
            },
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let me = w.add_player(
            "Minor".into(),
            PlayerKind::CityState,
            c6_core::GovernmentKind::Chiefdom,
        );
        lifecycle::apply_found_city(&mut w, me, UnitId::NONE, PlotId::new(78), "City".into());
        w.set_active_player(me);
        w.complete_tech(me, c6_core::TechKind::Pottery);
        (Simulator::from_snapshot(s), me)
    }

    #[test]
    fn shared_costs_match_individual_lookahead_with_current_research_and_hidden_nodes() {
        use crate::npc::development::Costs;
        let r = stock_rules();
        let (sim, me) = minor();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        {
            let mut w = state.world_mut(&mut context);
            w.set_current_tech(me, Some(c6_core::TechKind::Writing));
            w.set_current_civic(me, Some(c6_core::CivicKind::CodeOfLaws));
            w.set_science_overflow(me, 237);
            w.set_culture_overflow(me, 99);
            w.set_world_era(c6_rules::Era::Medieval);
        }
        let sim = Simulator::from_snapshot(state);
        let v = PlayerView::from_simulator(&sim, me).unwrap();
        let costs = Costs::new(&v);
        let base = Research::new(&v);
        let shared = base.with_costs(&costs);
        for t in &r.techs {
            assert_eq!(shared.tech_cost(&v, t.kind), v.technology_cost(t.kind));
        }
        for c in &r.civics {
            assert_eq!(shared.civic_cost(&v, c.kind), v.civic_cost(c.kind));
        }
        for delay in [false, true] {
            for t in &r.techs {
                assert_eq!(
                    base.tech_estimate(&v, t.kind, delay),
                    shared.tech_estimate(&v, t.kind, delay),
                    "{:?}",
                    t.kind
                );
            }
            for c in &r.civics {
                assert_eq!(
                    base.civic_estimate(&v, c.kind, delay),
                    shared.civic_estimate(&v, c.kind, delay),
                    "{:?}",
                    c.kind
                );
            }
        }
    }

    #[test]
    fn ayutthaya_military_tradition_uses_strength_at_activation() {
        let (sim, me) = minor();
        // XP2 turn 15, two full-strength Warriors. The civic analyst's
        // solo score is stored before prerequisite values are added.
        for (strength, expected) in [(0, 13895), (40, 84039)] {
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            state
                .world_mut(&mut context)
                .set_military_strength_without_gold(me, strength);
            let sim = Simulator::from_snapshot(state);
            let v = PlayerView::from_simulator(&sim, me).unwrap();
            let (research, cities) = Research::forecasts(&v);
            let scores = Scores::new(&v, &[], research, &cities, BitMask128::EMPTY, 0, false);
            assert_eq!(
                scores.solo(
                    &v,
                    Goal::Civic(c6_core::CivicKind::MilitaryTradition),
                    59,
                    &Previews::default(),
                    &Preferences::default()
                ),
                expected
            );
        }
    }

    #[test]
    fn military_score_preserves_prior_proposal_and_per_city_turns() {
        use crate::npc::production::Military;
        let r = stock_rules();
        let (sim, me) = minor();
        let v = PlayerView::from_simulator(&sim, me).unwrap();
        let (research, cities) = Research::forecasts(&v);
        let archer = r.unit(c6_core::UnitKind::Archer);
        let tech = archer.prereq_tech.unwrap();
        let item = c6_sim::state::ProductionItem::Unit(c6_core::UnitKind::Archer);
        let city = cities[0].city();
        let switch = city
            .active_order()
            .is_some_and(|q| q.item.unit() != Some(c6_core::UnitKind::Archer));
        let turn = 5
            + Research::new(&v).tech(&v, tech)
            + v.production_turns(city.id, item).unwrap()
            + 10 * i32::from(switch);
        let discount = v.game_speed().inverse_q8(512);
        let horizon = v.game_speed().adjust(100);
        let [(base, first), (renewed, second)] = [false, true].map(|proposed| {
            let mut prior = BitMask128::EMPTY;
            if proposed {
                prior.insert(tech.index());
            }
            let scores = Scores::new(&v, &[], research, &cities, prior, 0, false);
            let income = Military::assess(&v, city, &[], prior)
                .unit_income(&v, city, archer)
                .unwrap();
            let stream = |t| crate::npc::value::income(income, discount, t);
            let expected = (stream(horizon) - stream(turn)).clamp(0, 50 * 256) * 10;
            (
                scores.solo(
                    &v,
                    Goal::Tech(tech),
                    2,
                    &Previews::default(),
                    &Preferences::default(),
                ),
                expected,
            )
        });
        assert!(second > first);
        assert_eq!(renewed - base, second - first);
    }
}
