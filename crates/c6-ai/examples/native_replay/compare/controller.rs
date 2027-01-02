//! A single input cursor for the driver and all nested controller calls.
use super::{Event, Kind, Result, key, orders, seat};
use crate::archive::Recording;
use c6_core::{CityId, CivicKind, GovernmentKind, PlayerId};
use c6_sim::{
    CityOrder, Command, DiplomacyOrder,
    runtime::{Actions, Controller, Signal},
    state::{
        GameState,
        diplomacy::{DiplomaticMission, PromiseKind},
    },
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

// The runner and synchronous calls take turns reading the same stream.
// Observations encountered inside a call are checked when control returns.
struct Tape {
    source: std::ops::Range<usize>,
    observations: VecDeque<usize>,
    error: Option<String>,
}
pub(super) struct Recorded {
    data: Arc<Recording>,
    tape: Mutex<Tape>,
}

impl std::fmt::Debug for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recorded")
    }
}

pub(super) fn is_input(row: &Event) -> bool {
    matches!(
        row.name.as_deref(),
        Some("request_promise" | "answer_promise")
    ) || matches!(
        row.kind,
        Kind::Reaction | Kind::Review | Kind::Input | Kind::ReactionEnd | Kind::Action(_)
    ) || matches!(&row.kind,Kind::Draw(d) if d.source=="controller" || d.purpose=="Choose random agenda")
}

// Promises issued inside another operation are tagged as effects but
// still require controller input. Keep preceding observations for comparison.
fn observation(row: &Event, previous: Option<&Event>) -> bool {
    match &row.kind {
        Kind::Effect(_)
        | Kind::Grant { .. }
        | Kind::Selection
        | Kind::Unlock
        | Kind::WorkCreated(_)
        | Kind::Draw(_) => !is_input(row),
        Kind::Phase => {
            // Free Cities can grant a unit's prerequisite tech during activation.
            matches!(
                (row.owner.as_ref().copied(), row.name.as_deref()),
                (Some(62 | 63), Some("controller")) | (Some(63), Some("closed"))
            )
        }
        Kind::Clear => row.phase.as_deref() == Some("opening"),
        // Capture or suzerainty can trigger diplomacy before a controller choice.
        Kind::Action(_) => {
            trader_recall(row)
                || automatic_peace(row)
                || row.name.as_deref() == Some("declare_war")
                    && matches!(
                        row.arg.as_ref().copied().map(|n| n as i32),
                        Some(1348783716 | -82274681 | 32824901)
                    )
        }
        // A callback can follow an automated unit update within the same
        // closing phase. Keep both halves for comparison after the callback.
        Kind::Result(result) => previous.is_some_and(|start| {
            (matches!(start.kind, Kind::Effect(_)) || trader_recall(start))
                && result.action == start.event_index
        }),
        _ => false,
    }
}

pub(super) fn trader_recall(row: &Event) -> bool {
    row.name.as_deref() == Some("finish_moves")
        && row.unit_key.as_deref() == Some("UNIT_TRADER")
        && row.callers.get(3).is_some_and(|site| site == "3913ba")
}

pub(super) fn automatic_peace(row: &Event) -> bool {
    // City-states realign with their patron even when an envoy comes
    // from a quest or civic completion outside a player operation.
    row.name.as_deref() == Some("make_peace")
        && (row.parent_action.is_some()
            || row.owner.as_ref().copied().is_some_and(|id| id >= 6)
            || row.phase.as_deref() == Some("world"))
}

impl Tape {
    fn skip_observations(&mut self, rows: &[Event]) {
        while !self.source.is_empty()
            && observation(
                &rows[self.source.start],
                self.observations.back().map(|&i| &rows[i]),
            )
        {
            self.observations.push_back(self.source.next().unwrap());
        }
    }
}

impl Recorded {
    pub(super) fn new(data: Arc<Recording>, source: std::ops::Range<usize>) -> Arc<Self> {
        Arc::new(Self {
            data,
            tape: Mutex::new(Tape {
                source,
                observations: VecDeque::new(),
                error: None,
            }),
        })
    }
    pub(super) fn check(&self) -> Result<()> {
        if let Some(err) = self.tape.lock().unwrap().error.take() {
            return Err(err.into());
        }
        Ok(())
    }

    pub(super) fn next(&self) -> Result<Option<(usize, &Event)>> {
        let mut t = self.tape.lock().unwrap();
        if let Some(e) = t.error.take() {
            return Err(e.into());
        }
        Ok(t.observations
            .pop_front()
            .or_else(|| t.source.next())
            .map(|i| (i, &self.data.events[i])))
    }

    pub(super) fn parent(&self, effect: &Event) -> Option<&Event> {
        let parent = effect.parent_action.as_ref().copied()?;
        let events = &self.data.events;
        let i = events
            .binary_search_by_key(&u64::from(parent), |r| r.event_index)
            .ok()?;
        Some(&events[i])
    }

    // Only the later orders pass can confirm a failed controller bid.
    // Inspect the same activation without consuming the replacement.
    pub(super) fn retries_production(&self, request: &Event) -> bool {
        let Some(city) = request
            .operation()
            .ok()
            .and_then(|op| op.city.as_ref().copied())
        else {
            return false;
        };
        if request.phase.as_deref() != Some("controller") {
            return false;
        }
        let tape = self.tape.lock().unwrap();
        tape.source
            .clone()
            .map(|i| &self.data.events[i])
            .take_while(|r| r.step == request.step)
            .any(|r| {
                r.name.as_deref() == Some("city_operation")
                    && r.phase.as_deref() == Some("orders")
                    && r.type_key.as_deref() == Some("CITYOPERATION_BUILD")
                    && r.owner == request.owner
                    && r.operation().is_ok_and(|op| op.city == Some(city))
            })
    }

    /// A patron change can make peace and redeclare in a single call,
    /// including during opening civic rewards outside a parent operation.
    pub(super) fn redeclared(&self, peace: &Event) -> bool {
        let t = self.tape.lock().unwrap();
        let same_request = |r: &Event| {
            if let Some(parent) = peace.parent_action.as_ref().copied() {
                return matches!(r.kind, Kind::Effect(_)) && r.parent_action == Some(parent);
            }
            // UpdateSuzerain ends all old wars (including nested
            // minor peace calls) before declaring the new ones.
            // An envoy can both remove a patron and install another.
            // Match the common caller above those two branches, including
            // peace and war declarations by the patrons' other city-states.
            let Some(at) = peace
                .callers
                .iter()
                .position(|site| matches!(site.as_str(), "2edc6e" | "2ed8fd"))
            else {
                return false;
            };
            let same_update = if peace.callers[at] == "2ed8fd" {
                r.callers.iter().enumerate().any(|(i, site)| {
                    site == "2ed8fd" && r.callers.get(i + 2) == peace.callers.get(at + 2)
                })
            } else {
                r.callers.iter().any(|site| site == "2edc6e")
            };
            r.step == peace.step
                && same_update
                && (automatic_peace(r)
                    || r.name.as_deref() == Some("declare_war") && r.arg == Some(1348783716))
        };
        t.observations
            .iter()
            .copied()
            .chain(t.source.clone())
            .map(|i| &self.data.events[i])
            .take_while(|r| same_request(r))
            .any(|r| {
                r.name.as_deref() == Some("declare_war")
                    && (r.owner == peace.owner && r.choice == peace.choice
                        || r.owner.as_ref().copied().map(i64::from)
                            == peace.choice.as_ref().copied()
                            && r.choice.as_ref().copied()
                                == peace.owner.as_ref().copied().map(i64::from))
            })
    }

    pub(super) fn finish_request(&self) -> Result<()> {
        while let Some((_, row)) = self.next()? {
            if is_input(row) {
                return Err(format!(
                    "unconsumed {} at {}",
                    row.name.as_deref().unwrap_or_default(),
                    row.event_index
                )
                .into());
            }
        }
        Ok(())
    }

    fn input(&self) -> Result<&Event> {
        let mut t = self.tape.lock().unwrap();
        if let Some(e) = &t.error {
            return Err(e.clone().into());
        }
        t.skip_observations(&self.data.events);
        Ok(&self.data.events[t.source.next().ok_or("missing controller input")?])
    }

    fn respond(&self, actor: PlayerId, signal: Signal, actions: &mut Actions<'_>) -> Result<()> {
        if signal == Signal::ReviewPromises {
            loop {
                let mut t = self.tape.lock().unwrap();
                t.skip_observations(&self.data.events);
                let Some(row) = t
                    .source
                    .clone()
                    .next()
                    .map(|i| &self.data.events[i])
                    .filter(|row| {
                        row.name.as_deref() == Some("request_promise")
                            && row.turn == actions.state().turn()
                            && row.owner == Some(actor.index() as u32)
                    })
                else {
                    return Ok(());
                };
                t.source.next();
                drop(t);
                let target = seat(row.target.ok_or("missing target")?.try_into()?);
                let kind = match row.topic.as_deref() {
                    Some("settlement") => PromiseKind::Settlement,
                    Some("conversion") => PromiseKind::Conversion,
                    Some("espionage") => PromiseKind::Espionage,
                    Some("excavation") => PromiseKind::Excavation,
                    _ => return Err("unknown promise topic".into()),
                };
                actions
                    .issue(Command::Diplomacy(DiplomacyOrder::RequestPromise {
                        target,
                        kind,
                    }))
                    .map_err(|e| format!("{actor:?} requesting {kind:?} from {target:?}: {e:?}"))?;
            }
        }
        // Free Cities have no government or policy AI. Removing a wonder
        // slot still re-enacts NO_GOVERNMENT (63, 1805244). Adding one
        // produces no input.
        if signal == Signal::GovernmentSlotsChanged
            && actions
                .state()
                .players()
                .get(actor)
                .is_some_and(|p| p.kind == c6_sim::state::PlayerKind::FreeCities)
        {
            let mut t = self.tape.lock().unwrap();
            t.skip_observations(&self.data.events);
            if let Some(row) = self.data.events.get(t.source.start)
                && row.name.as_deref() == Some("government")
                && row.owner.as_ref().copied().map(seat) == Some(actor)
            {
                if row.turn != actions.state().turn() || row.choice != Some(-1) {
                    return Err(format!("unexpected Free Cities government at {row}").into());
                }
                t.source.next();
            }
            return Ok(());
        }
        let mut begin = self.input()?;
        // Losing a slot wonder can re-enact the current government before
        // the policy review (53, 1804883). Layout::rebuild already restored
        // the remaining slots. Verify the enactment against that government.
        if matches!(signal, Signal::GovernmentSlotsChanged)
            && begin.name.as_deref() == Some("government")
        {
            let player = actions
                .state()
                .players()
                .get(actor)
                .ok_or("missing government owner")?;
            if seat(begin.owner.ok_or("missing owner")?) != actor
                || begin.turn != actions.state().turn()
                || usize::try_from(begin.choice.ok_or("missing choice")?)?
                    != player.government.index()
            {
                return Err(format!("government rebuild disagrees with {begin}").into());
            }
            begin = self.input()?;
        }
        let matches = match signal {
            Signal::CivicCompleted(kind) => {
                matches!(begin.kind, Kind::Review)
                    && !begin.civic.is_none()
                    && civic(
                        actions.state(),
                        begin.civic.as_deref().ok_or("missing civic")?,
                    )? == kind
            }
            Signal::GovernmentSlotsChanged => {
                matches!(begin.kind, Kind::Review) && begin.civic.is_none()
            }
            Signal::TechnologyAdded(kind) => {
                begin.name.as_deref() == Some("tech_added")
                    && key(begin.key.as_deref().ok_or("missing tech")?)
                        .eq_ignore_ascii_case(&actions.state().rules().tech(kind).key)
            }
            Signal::ReligionCreated => begin.name.as_deref() == Some("religion_created"),
            Signal::BeliefEarned => begin.name.as_deref() == Some("belief_earned"),
            Signal::PromiseRequested(..) => begin.name.as_deref() == Some("answer_promise"),
            Signal::ReviewPromises => unreachable!(),
        };
        if !matches
            || seat(begin.owner.ok_or("missing owner")?) != actor
            || begin.turn != actions.state().turn()
        {
            return Err(format!(
                "unexpected {signal:?} for {actor:?} at event {} ({})",
                begin.event_index,
                begin.name.as_deref().unwrap_or_default()
            )
            .into());
        }
        if let Signal::PromiseRequested(requester, kind) = signal {
            if seat(begin.requester.ok_or("missing requester")?.try_into()?) != requester {
                return Err("wrong promise requester".into());
            }
            let accept = begin.accept.ok_or("missing promise reply")?;
            return actions
                .issue(Command::Diplomacy(DiplomacyOrder::AnswerPromise {
                    requester,
                    kind,
                    accept,
                }))
                .map_err(|e| format!("promise response: {e:?}").into());
        }
        let scope = begin.scope.ok_or("missing scope")?;
        let mut cards = Vec::new();
        loop {
            let row = self.input()?;
            if row.scope != Some(scope) {
                return Err(format!(
                    "expected reaction {scope} at {} ({})",
                    row.event_index,
                    row.name.as_deref().unwrap_or_default()
                )
                .into());
            }
            // PurchaseAndSlotPolicies sends one message per changed slot.
            // Keep consecutive assignments in this review in request order
            // and consume the policy change once for the whole edit.
            if matches!(
                signal,
                Signal::CivicCompleted(_) | Signal::GovernmentSlotsChanged
            ) && row.name.as_deref() == Some("slot_policy")
                && seat(row.owner.ok_or("missing owner")?) == actor
            {
                cards.push(placement(actions.state(), actor, row)?);
                continue;
            }
            if !cards.is_empty() {
                actions
                    .issue(Command::Progression(
                        c6_sim::ProgressionOrder::EditPolicySlots {
                            clear: vec![],
                            add: std::mem::take(&mut cards),
                        },
                    ))
                    .map_err(|e| format!("policy review {scope}: {e:?}"))?;
            }
            if let Kind::Draw(d) = &row.kind
                && d.source == "controller"
            {
                let cursor = actions.state().rng().gameplay;
                if actor == seat(63) && d.purpose == "BT Research Choice" {
                    if cursor.call_count() != d.draw + 1 {
                        return Err("missing automatic research roll".into());
                    }
                    continue;
                }
                if d.seed != cursor.seed() || d.draw != cursor.call_count() {
                    return Err(format!("wrong controller draw at {cursor:?}").into());
                }
                actions.draw(d.bound);
                continue;
            }
            if seat(row.owner.ok_or("missing owner")?) != actor {
                return Err("wrong reaction actor".into());
            }
            if matches!(row.kind, Kind::ReactionEnd) {
                return Ok(());
            }
            let s = actions.state();
            let cmd = match signal {
                Signal::TechnologyAdded(_) => {
                    let cmd = orders::research(s, row).ok_or("missing technology choice")?;
                    if actor == seat(63) {
                        let Command::Progression(c6_sim::ProgressionOrder::ChooseTech { tech }) =
                            cmd
                        else {
                            return Err("expected technology".into());
                        };
                        if s.players().get(actor).unwrap().current_tech != Some(tech) {
                            return Err(format!("expected automatic research {tech:?}").into());
                        }
                        continue;
                    }
                    cmd
                }
                Signal::ReligionCreated if row.name.as_deref() == Some("found_religion") => {
                    let choice = usize::try_from(row.choice.ok_or("missing choice")?)?;
                    let kind = c6_rules::ReligionKind::ALL
                        .into_iter()
                        .find(|k| k.definition_index() == choice)
                        .ok_or("unknown religion")?;
                    Command::Religion(c6_sim::ReligionOrder::DefineReligion {
                        kind,
                        custom_name: None,
                    })
                }
                Signal::BeliefEarned if row.name.as_deref() == Some("add_belief") => {
                    Command::Religion(c6_sim::ReligionOrder::AddBelief {
                        belief: orders::belief(s, row.key.as_deref().ok_or("missing key")?)
                            .ok_or("unknown belief")?,
                    })
                }
                Signal::CivicCompleted(_) | Signal::GovernmentSlotsChanged => {
                    if row.name.as_deref() == Some("next_civic") && row.civic != begin.civic {
                        return Err("wrong queue trigger".into());
                    }
                    policy_command(s, actor, row)?
                }
                _ => return Err(format!("unexpected input {row}").into()),
            };
            actions.issue(cmd).map_err(|e| {
                format!(
                    "event {} {}: {e:?}",
                    row.event_index,
                    row.name.as_deref().unwrap_or_default()
                )
            })?;
        }
    }

    // Nationalism combines the leader's weights with the private victory
    // strategies of the major AI, including retries for incompatible draws.
    fn strategy_choice(
        &self,
        actor: PlayerId,
        actions: &mut Actions<'_>,
    ) -> Result<c6_rules::RandomAgenda> {
        let mut tape = self.tape.lock().unwrap();
        let rows = &self.data.events;
        tape.skip_observations(rows);
        for attempt in 0..=5 {
            let row = rows
                .get(tape.source.start)
                .ok_or("truncated agenda choice")?;
            if let Kind::Draw(d) = &row.kind
                && d.purpose == "Choose random agenda"
            {
                let cursor = actions.state().rng().gameplay;
                if d.seed != cursor.seed() || d.draw != cursor.call_count() || attempt == 5 {
                    return Err(format!("unexpected agenda roll at {cursor:?}").into());
                }
                actions.draw(d.bound);
                tape.source.next();
            } else if attempt > 0
                && row.name.as_deref() == Some("agenda")
                && row.owner == Some(actor.index() as u32)
            {
                // Leave the selection for the ordinary post-command comparison.
                return Ok(crate::opening::agenda(
                    row.key.as_deref().ok_or("missing agenda")?,
                )?);
            } else {
                return Err(format!("expected agenda choice for {actor:?} at {row}").into());
            }
        }
        unreachable!()
    }

    fn checked<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.tape
                    .lock()
                    .unwrap()
                    .error
                    .get_or_insert_with(|| e.to_string());
                None
            }
        }
    }
}
impl Controller for Recorded {
    fn favored_agenda(
        &self,
        actor: PlayerId,
        actions: &mut Actions<'_>,
    ) -> Option<c6_rules::RandomAgenda> {
        self.checked(self.strategy_choice(actor, actions))
    }

    fn captured_city(
        &self,
        s: &GameState,
        actor: PlayerId,
        city: CityId,
    ) -> Option<c6_sim::CaptureDisposition> {
        self.checked(self.input().and_then(|row| {
            if row.type_key.as_deref() == Some("CITYCOMMAND_DESTROY")
                && seat(row.owner.ok_or("missing owner")?) == actor
                && let Some(Command::City(CityOrder::ResolveCapture { disposition, .. })) =
                    orders::city(s, actor, city, row)
            {
                return Ok(disposition);
            }
            Err(format!("expected disposition of {city:?}, got {row}").into())
        }))
    }
    fn diplomatic_proposal(
        &self,
        _: &GameState,
        host: PlayerId,
        sender: PlayerId,
        _: DiplomaticMission,
    ) -> Option<bool> {
        self.checked(self.input().and_then(|row| {
            if row.name.as_deref() == Some("mission_reply")
                && seat(row.owner.ok_or("missing owner")?) == host
                && seat(row.target.ok_or("missing target")?.try_into()?) == sender
            {
                match row.answer.ok_or("missing answer")?.try_into()? {
                    1 => return Ok(true),
                    2 => return Ok(false),
                    _ => (),
                }
            }
            Err(format!("expected mission response from {host:?}, got {row}").into())
        }))
    }
    fn react(&self, actor: PlayerId, signal: Signal, actions: &mut Actions<'_>) {
        self.checked(self.respond(actor, signal, actions));
    }
}

pub(super) fn policy_command(s: &GameState, actor: PlayerId, a: &Event) -> Result<Command> {
    use c6_sim::{ProgressionOrder::*, ResearchMode, ResearchSelection};
    Ok(Command::Progression(match a.name.as_deref() {
        Some("government") => SetGovernment {
            government: GovernmentKind::new(a.choice.ok_or("missing choice")?.try_into()?),
        },
        Some("slot_policy") => EditPolicySlots {
            clear: vec![],
            add: vec![placement(s, actor, a)?],
        },
        Some("next_civic") => {
            // A completion ballot pushes even an already queued civic, as
            // WorldMut::vote_civic does. The UI's Append filters duplicates.
            let player = s.players().get(actor).ok_or("missing civic voter")?;
            let mut queue: Vec<_> = player.civic_queue().collect();
            queue.push(civic(s, a.key.as_deref().ok_or("missing key")?)?);
            QueueCivic {
                selection: ResearchSelection::Path(queue),
                mode: ResearchMode::Exclusive,
            }
        }
        _ => return Err(format!("unexpected policy input {a}").into()),
    }))
}

fn placement(s: &GameState, actor: PlayerId, a: &Event) -> Result<c6_sim::state::PolicyPlacement> {
    let p = s.players().get(actor).ok_or("policy owner")?;
    let positions = c6_sim::progression::government::policy_positions(s, p);
    let position = *positions
        .get(usize::try_from(a.arg.ok_or("missing arg")?)?)
        .ok_or("missing card slot")?;
    let policy = crate::government::card(s.rules(), a.key.as_deref().ok_or("missing policy")?)?;
    Ok(c6_sim::state::PolicyPlacement { policy, position })
}

pub(super) fn civic(s: &GameState, name: &str) -> Result<CivicKind> {
    orders::civic(s, name).ok_or_else(|| "unknown civic".into())
}
