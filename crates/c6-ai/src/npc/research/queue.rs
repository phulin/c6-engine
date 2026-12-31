//! Completion signals precede the next tree evaluation. The active bids
//! carry their original first prerequisite through the completion. A fresh
//! tree would replace it with a newly unlocked node and change the vote.
use super::*;
use c6_sim::{ResearchMode, ResearchSelection};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Bid<K> {
    goal: K,
    first: K,
    value: i32,
    scored: bool,
    leaf: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Pending {
    // Technology adds the unresolved prerequisites' solo contributions
    // again on completion. Civic completion uses the existing bids as-is.
    techs: Vec<(Bid<TechKind>, i32)>,
    civics: Vec<Bid<CivicKind>>,
}

impl Pending {
    pub(in crate::npc) fn prior_tech_proposals(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.techs
            .iter()
            .filter(|(bid, _)| bid.scored)
            .map(|(bid, _)| bid.goal)
    }
    pub(super) fn record(&mut self, v: &PlayerView<'_>, rows: &[Entry], science: bool) {
        // Ownership, the first step and depth cutoff are cached until
        // Evaluate runs again. A completion does not mark a bid owned.
        let unresolved = rows.iter().filter(|e| e.turns != 0);
        if science {
            self.techs.clear();
            self.techs.extend(unresolved.map(|e| {
                (
                    Bid {
                        goal: v.rules().techs[e.id].kind,
                        first: v.rules().techs[e.next].kind,
                        value: e.full,
                        scored: e.turns > 0,
                        leaf: e.leaf,
                    },
                    e.solo,
                )
            }));
        } else {
            self.civics.clear();
            self.civics.extend(unresolved.map(|e| Bid {
                goal: v.rules().civics[e.id].kind,
                first: v.rules().civics[e.next].kind,
                value: e.full,
                scored: e.turns > 0,
                leaf: e.leaf,
            }));
        }
    }
}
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
            .techs
            .iter()
            .map(|(bid, solo)| Entry {
                id: bid.goal.index(),
                next: bid.first.index(),
                turns: if bid.scored { 1 } else { -1 },
                index: v.rules().tech(bid.goal).collection_index,
                prereqs: BitMask128::EMPTY,
                solo: *solo,
                full: bid.value,
                leaf: bid.leaf,
            })
            .collect::<Vec<_>>();
        let mut legal = v.iter_available_techs().collect::<Vec<_>>();
        legal.sort_by_key(|&t| v.rules().tech(t).collection_index);
        self.queue_tech(v, rng, best(&rows, true), legal, None)
    }

    pub(in crate::npc) fn after_completion(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        if p.cities.is_empty() && p.kind != c6_sim::state::PlayerKind::FreeCities {
            return None;
        }
        use c6_sim::state::reports::ResearchCompletion;
        // Both callbacks fire even when an off-queue boost finishes an
        // item. A chained grant may put either track first.
        while let Some(&report) = p
            .research_reports
            .get(self.activation.research_reports_read)
        {
            self.activation.research_reports_read += 1;
            let known = report.known;
            match report.completion {
                ResearchCompletion::Technology { tech: done, .. } => {
                    let mut rows = v
                        .rules()
                        .techs
                        .iter()
                        .map(|t| Entry {
                            id: t.kind.index(),
                            next: t.kind.index(),
                            index: t.collection_index,
                            prereqs: v
                                .technology_node(t.kind)
                                .map(|n| n.prereqs)
                                .unwrap_or_default(),
                            turns: 0,
                            solo: 0,
                            full: 0,
                            leaf: false,
                        })
                        .collect::<Vec<_>>();
                    for &(bid, solo) in &self.pending_research.techs {
                        let row = &mut rows[bid.goal.index()];
                        row.turns = if bid.scored { 1 } else { -1 };
                        row.solo = solo;
                        row.next = bid.first.index();
                    }
                    aggregate(&mut rows, known, true);
                    for (bid, _) in &mut self.pending_research.techs {
                        let row = &mut rows[bid.goal.index()];
                        row.leaf = bid.leaf;
                        if bid.scored {
                            bid.value += row.full - row.solo;
                            if self.preferences.favors(bid.goal) {
                                bid.value = bid.value * 3 >> 1;
                            }
                        }
                        row.full = bid.value;
                    }
                    // Completion executes active contracts after CalculateFullValue.
                    for (tech, _, value) in self.requests(v) {
                        if let Some(t) = tech
                            && !known.contains(t.index())
                            && rows[t.index()].full >= 0
                            && let Some((bid, _)) = self
                                .pending_research
                                .techs
                                .iter_mut()
                                .find(|(b, _)| b.goal == t)
                        {
                            bid.value += value / 256 * 256;
                            rows[t.index()].full = bid.value;
                        }
                    }
                    let candidate = best_after(&mut rows, true, done.index());
                    let mut legal = v
                        .rules()
                        .techs
                        .iter()
                        .filter(|d| {
                            v.technology_node(d.kind)
                                .is_some_and(|n| n.available(known, d.repeatable))
                        })
                        .map(|d| d.kind)
                        .collect::<Vec<_>>();
                    legal.sort_by_key(|&t| v.rules().tech(t).collection_index);
                    if let Some(order) =
                        self.queue_tech(v, rng, candidate, legal, Some((known, done)))
                    {
                        return Some(order);
                    }
                }
                ResearchCompletion::Civic { civic: done, .. } => {
                    let mut rows = self
                        .pending_research
                        .civics
                        .iter()
                        .map(|bid| Entry {
                            id: bid.goal.index(),
                            next: bid.first.index(),
                            index: v.rules().civic(bid.goal).collection_index,
                            prereqs: BitMask128::EMPTY,
                            turns: if bid.scored { 1 } else { -1 },
                            solo: 0,
                            full: bid.value,
                            leaf: false,
                        })
                        .collect::<Vec<_>>();
                    if let Some(order) = self.queue_civic(
                        v,
                        rng,
                        best_after(&mut rows, false, done.index()),
                        Some((known, done)),
                    ) {
                        return Some(order);
                    }
                }
            }
        }
        None
    }

    pub(super) fn queue_tech(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        candidate: Option<Entry>,
        mut legal: Vec<TechKind>,
        completion: Option<(BitMask128, TechKind)>,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        let known = completion.map_or(p.techs, |c| c.0);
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
        // SetResearchingTech is exclusive, then the setter pops the
        // finished front. A later grant can consume this choice too.
        if completion.is_some_and(|(_, done)| {
            done == tech || (!known.contains(tech.index()) && p.has_tech(tech))
        }) {
            return p
                .current_tech
                .is_some()
                .then_some(ProgressionOrder::QueueTech {
                    selection: ResearchSelection::Path(Vec::new()),
                    mode: ResearchMode::Exclusive,
                });
        }
        (p.current_tech != Some(tech) || p.tech_queue().nth(1).is_some())
            .then_some(ProgressionOrder::ChooseTech { tech })
    }
    pub(super) fn queue_civic(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        candidate: Option<Entry>,
        completion: Option<(BitMask128, CivicKind)>,
    ) -> Option<ProgressionOrder> {
        let p = v.player();
        let known = completion.map_or(p.civics, |c| c.0);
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
        // CultureAi pushes behind the surviving queue, whereas Research
        // always selects a technology exclusively.
        if p.current_civic.is_none() {
            // Without a surviving predecessor the queued vote has
            // already been popped if a later grant completed it.
            if completion.is_some_and(|(_, done)| {
                civic == done || (!known.contains(civic.index()) && p.has_civic(civic))
            }) {
                return None;
            }
            return Some(ProgressionOrder::ChooseCivic { civic });
        }
        Some(ProgressionOrder::QueueCivic {
            selection: ResearchSelection::Single(civic),
            mode: ResearchMode::CivicCompletion {
                report: self.activation.research_reports_read - 1,
            },
        })
    }
}

fn best_after(rows: &mut [Entry], science: bool, done: usize) -> Option<Entry> {
    if rows.iter().any(|r| r.turns != 0 && r.next != done) {
        for row in rows.iter_mut().filter(|r| r.next == done) {
            row.turns = 0;
        }
    }
    best(rows, science)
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

    #[test]
    fn in_turn_completion_preserves_review_and_the_suspended_cursor() {
        use crate::npc::{Activation, dispatch::Review, tactics::Progress};
        let (sim, me) = minor();
        let v = PlayerView::from_simulator(&sim, me).unwrap();
        let mut driver = NpcDriver::new();
        let seat = driver.state.seat_mut(me);
        seat.activation = Activation::new(v.turn());
        seat.activation.progress = Progress::Fortify { cursor: 4 };
        seat.activation.review = Review::Field;
        let mut before = seat.activation.clone();
        before.research_reports_read = 1;
        before.military_danger = v.spatial_queries(Default::default()).observed_influence();

        assert!(matches!(
            driver.decide(&sim).command(),
            Command::Progression(ProgressionOrder::ChooseTech { .. })
        ));
        assert_eq!(driver.state().seats[me.index()].activation, before);
    }

    #[test]
    fn completion_uses_the_prior_bids_before_setup_and_after_restore() {
        let r = stock_rules();
        let (sim, me) = minor();
        let v = PlayerView::from_simulator(&sim, me).unwrap();
        assert!(
            v.iter_available_techs()
                .collect::<Vec<_>>()
                .contains(&c6_core::TechKind::Writing)
        );
        for (priority, expected) in [
            (1, c6_core::TechKind::AnimalHusbandry),
            (3, c6_core::TechKind::Mining),
        ] {
            let mut driver = NpcDriver::new();
            let seat = driver.state.seat_mut(me);
            seat.research_target = Some(c6_core::TechKind::Writing);
            let pending = &mut seat.pending_research;
            for (goal, first, value) in [
                (c6_core::TechKind::Writing, c6_core::TechKind::Pottery, 100),
                (
                    c6_core::TechKind::Mining,
                    c6_core::TechKind::Mining,
                    priority,
                ),
                (
                    c6_core::TechKind::AnimalHusbandry,
                    c6_core::TechKind::AnimalHusbandry,
                    2,
                ),
            ] {
                pending.techs.push((
                    Bid {
                        goal,
                        first,
                        value,
                        scored: true,
                        leaf: false,
                    },
                    value,
                ));
            }
            // Both observers now see the same legal tree. Writing's high
            // bid was for the just-finished Pottery step and loses.
            let mut cold = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
            );
            let decision = driver.decide(&sim);
            assert_eq!(
                decision.command(),
                &Command::Progression(ProgressionOrder::ChooseTech { tech: expected })
            );
            assert_eq!(cold.decide(&sim), decision);
            assert_eq!(driver.state(), cold.state());

            let mut sim = Simulator::from_snapshot(sim.snapshot());
            sim.execute_decision(me, decision).unwrap();
        }

        // Fallback rolls once, only when the civic actually completed.
        let mut driver = NpcDriver::new();
        let mut expected_rng = sim.state().rng().gameplay;
        let mut s = sim.snapshot();
        {
            let mut context = c6_sim::SimRuntime::setup();
            let mut world = s.world_mut(&mut context);
            world.clear_research_reports(me);
            world.complete_civic(me, c6_core::CivicKind::CodeOfLaws);
        }
        let mut sim = Simulator::from_snapshot(s);
        let v = PlayerView::from_simulator(&sim, me).unwrap();
        let mut legal = v.iter_available_civics().collect::<Vec<_>>();
        legal.sort_by_key(|&k| r.civic(k).collection_index);
        let civic = legal[expected_rng.draw_index(legal.len())];
        let decision = driver.decide_from_view(&v);
        assert_eq!(
            *decision.command(),
            Command::Progression(ProgressionOrder::ChooseCivic { civic })
        );
        sim.execute_decision(me, decision).unwrap();
        assert_eq!(sim.state().rng().gameplay, expected_rng);
    }
}
