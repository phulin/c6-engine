//! A single input cursor for the driver and all nested controller calls.
use super::{Result, Value, key, orders, seat};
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
type Rows = Box<dyn Iterator<Item = std::result::Result<Value, String>> + Send>;
struct Tape {
    source: std::iter::Peekable<Rows>,
    observations: VecDeque<Value>,
    error: Option<String>,
}
pub(super) struct Recorded(Mutex<Tape>);

impl std::fmt::Debug for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recorded")
    }
}

pub(super) fn is_input(row: &Value) -> bool {
    matches!(
        row["name"].as_str(),
        Some("request_promise" | "answer_promise")
    ) || matches!(
        row["kind"].as_str(),
        Some("reaction" | "review" | "input" | "reaction_end" | "action")
    ) || row["kind"] == "draw" && row["source"] == "controller"
}

// Promises issued inside another operation are tagged as effects but
// still require controller input. Keep preceding observations for comparison.
fn observation(row: &Value, previous: Option<&Value>) -> bool {
    match row["kind"].as_str() {
        Some("effect" | "grant" | "selection" | "unlock" | "work_created" | "draw") => {
            !is_input(row)
        }
        Some("phase") => {
            row["owner"] == 63 && matches!(row["name"].as_str(), Some("controller" | "closed"))
        }
        Some("clear") => row["phase"] == "opening",
        // Capture or suzerainty can trigger diplomacy before a controller choice.
        Some("action") => {
            trader_recall(row)
                || automatic_peace(row)
                || row["name"] == "declare_war"
                    && matches!(
                        row["arg"].as_i64().map(|n| n as i32),
                        Some(1348783716 | -82274681 | 32824901)
                    )
        }
        // A callback can follow an automated unit update within the same
        // closing phase. Keep both halves for comparison after the callback.
        Some("result") => previous.is_some_and(|start| {
            (start["kind"] == "effect" || trader_recall(start))
                && row["action"] == start["event_index"]
        }),
        _ => false,
    }
}

pub(super) fn trader_recall(row: &Value) -> bool {
    row["name"] == "finish_moves"
        && row["unit_key"] == "UNIT_TRADER"
        && row["callers"].get(3).is_some_and(|site| site == "3913ba")
}

pub(super) fn automatic_peace(row: &Value) -> bool {
    // City-states realign with their patron even when an envoy comes
    // from a quest or civic completion outside a player operation.
    row["name"] == "make_peace"
        && (row["parent_action"].is_number()
            || row["owner"].as_u64().is_some_and(|id| id >= 6)
            || row["phase"] == "world")
}

impl Tape {
    fn skip_observations(&mut self) {
        while let Some(Ok(row)) = self.source.next_if(|item| {
            item.as_ref()
                .is_ok_and(|row| observation(row, self.observations.back()))
        }) {
            self.observations.push_back(row);
        }
    }
}

impl Recorded {
    pub(super) fn new(source: impl Iterator<Item = Result<Value>> + Send + 'static) -> Arc<Self> {
        let source: Rows = Box::new(source.map(|row| row.map_err(|err| err.to_string())));
        Arc::new(Self(Mutex::new(Tape {
            source: source.peekable(),
            observations: VecDeque::new(),
            error: None,
        })))
    }
    pub(super) fn check(&self) -> Result<()> {
        if let Some(err) = self.0.lock().unwrap().error.take() {
            return Err(err.into());
        }
        Ok(())
    }

    pub(super) fn next(&self) -> Result<Option<Value>> {
        let mut t = self.0.lock().unwrap();
        if let Some(e) = t.error.take() {
            return Err(e.into());
        }
        if let Some(row) = t.observations.pop_front() {
            return Ok(Some(row));
        }
        Ok(t.source.next().transpose()?)
    }

    /// A patron change can make peace and redeclare in a single call,
    /// including during opening civic rewards outside a parent operation.
    pub(super) fn redeclared(&self, peace: &Value) -> bool {
        let mut t = self.0.lock().unwrap();
        let same_request = |r: &Value| {
            if let Some(parent) = peace["parent_action"].as_u64() {
                return r["kind"] == "effect" && r["parent_action"] == parent;
            }
            r["step"] == peace["step"]
                && r["name"] == "declare_war"
                && r["arg"] == 1348783716
                && peace["callers"].get(1).is_some_and(|site| site == "2edc6e")
                && r["callers"].as_array().and_then(|v| v.get(1..))
                    == peace["callers"].as_array().and_then(|v| v.get(1..))
        };
        while let Some(Ok(row)) = t.source.next_if(|v| v.as_ref().is_ok_and(&same_request)) {
            t.observations.push_back(row);
        }
        t.observations
            .iter()
            .take_while(|r| same_request(r))
            .any(|r| {
                r["name"] == "declare_war"
                    && (r["owner"] == peace["owner"] && r["choice"] == peace["choice"]
                        || r["owner"] == peace["choice"] && r["choice"] == peace["owner"])
            })
    }

    pub(super) fn finish_request(&self) -> Result<()> {
        while let Some(row) = self.next()? {
            if is_input(&row) {
                return Err(format!("unconsumed {} at {}", row["name"], row["event_index"]).into());
            }
        }
        Ok(())
    }

    fn input(&self) -> Result<Value> {
        let mut t = self.0.lock().unwrap();
        if let Some(e) = &t.error {
            return Err(e.clone().into());
        }
        t.skip_observations();
        Ok(t.source.next().ok_or("missing controller input")??)
    }

    fn respond(&self, actor: PlayerId, signal: Signal, actions: &mut Actions<'_>) -> Result<()> {
        if signal == Signal::ReviewPromises {
            loop {
                let mut t = self.0.lock().unwrap();
                t.skip_observations();
                let request = t.source.next_if(|item| {
                    item.as_ref().is_ok_and(|row| {
                        row["name"] == "request_promise"
                            && row["turn"] == actions.state().turn()
                            && row["owner"] == actor.index()
                    })
                });
                drop(t);
                let Some(row) = request.transpose()? else {
                    return Ok(());
                };
                let target = seat(number(&row, "target")?);
                let kind = match row["topic"].as_str() {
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
        let mut begin = self.input()?;
        // Losing a slot wonder can re-enact the current government before
        // the policy review (53, 1804883). Layout::rebuild already restored
        // the remaining slots. Verify the enactment against that government.
        if matches!(signal, Signal::GovernmentSlotsChanged) && begin["name"] == "government" {
            let player = actions
                .state()
                .players()
                .get(actor)
                .ok_or("missing government owner")?;
            if seat(number(&begin, "owner")?) != actor
                || begin["turn"] != actions.state().turn()
                || number(&begin, "choice")? as usize != player.government.index()
            {
                return Err(format!("government rebuild disagrees with {begin}").into());
            }
            begin = self.input()?;
        }
        let matches = match signal {
            Signal::CivicCompleted(kind) => {
                begin["kind"] == "review"
                    && !begin["civic"].is_null()
                    && civic(actions.state(), &begin["civic"])? == kind
            }
            Signal::GovernmentSlotsChanged => begin["kind"] == "review" && begin["civic"].is_null(),
            Signal::TechnologyAdded(kind) => {
                begin["name"] == "tech_added"
                    && key(begin["key"].as_str().ok_or("missing tech")?)
                        .eq_ignore_ascii_case(&actions.state().rules().tech(kind).key)
            }
            Signal::ReligionCreated => begin["name"] == "religion_created",
            Signal::BeliefEarned => begin["name"] == "belief_earned",
            Signal::PromiseRequested(..) => begin["name"] == "answer_promise",
            Signal::ReviewPromises => unreachable!(),
        };
        if !matches
            || seat(number(&begin, "owner")?) != actor
            || begin["turn"] != actions.state().turn()
        {
            return Err(format!(
                "unexpected {signal:?} for {actor:?} at event {} ({})",
                begin["event_index"], begin["name"]
            )
            .into());
        }
        if let Signal::PromiseRequested(requester, kind) = signal {
            if seat(number(&begin, "requester")?) != requester {
                return Err("wrong promise requester".into());
            }
            let accept = begin["accept"].as_bool().ok_or("missing promise reply")?;
            return actions
                .issue(Command::Diplomacy(DiplomacyOrder::AnswerPromise {
                    requester,
                    kind,
                    accept,
                }))
                .map_err(|e| format!("promise response: {e:?}").into());
        }
        let scope = number(&begin, "scope")?;
        let mut cards = Vec::new();
        loop {
            let row = self.input()?;
            if row["scope"] != scope {
                return Err(format!(
                    "expected reaction {scope} at {} ({})",
                    row["event_index"], row["name"]
                )
                .into());
            }
            // PurchaseAndSlotPolicies sends one message per changed slot.
            // Keep consecutive assignments in this review in request order
            // and consume the policy change once for the whole edit.
            if matches!(
                signal,
                Signal::CivicCompleted(_) | Signal::GovernmentSlotsChanged
            ) && row["name"] == "slot_policy"
                && seat(number(&row, "owner")?) == actor
            {
                cards.push(placement(actions.state(), actor, &row)?);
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
            if row["kind"] == "draw" && row["source"] == "controller" {
                let cursor = actions.state().rng().gameplay;
                if actor == seat(63) && row["purpose"] == "BT Research Choice" {
                    if cursor.call_count() != number(&row, "draw")? + 1 {
                        return Err("missing automatic research roll".into());
                    }
                    continue;
                }
                if row["seed"] != cursor.seed() || row["draw"] != cursor.call_count() {
                    return Err(format!("wrong controller draw at {cursor:?}").into());
                }
                actions.draw(number(&row, "bound")?);
                continue;
            }
            if seat(number(&row, "owner")?) != actor {
                return Err("wrong reaction actor".into());
            }
            if row["kind"] == "reaction_end" {
                return Ok(());
            }
            let s = actions.state();
            let cmd = match signal {
                Signal::TechnologyAdded(_) => {
                    let cmd = orders::research(s, &row).ok_or("missing technology choice")?;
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
                Signal::ReligionCreated if row["name"] == "found_religion" => {
                    let choice = number(&row, "choice")? as usize;
                    let kind = c6_rules::ReligionKind::ALL
                        .into_iter()
                        .find(|k| k.definition_index() == choice)
                        .ok_or("unknown religion")?;
                    Command::Religion(c6_sim::ReligionOrder::DefineReligion {
                        kind,
                        custom_name: None,
                    })
                }
                Signal::BeliefEarned if row["name"] == "add_belief" => {
                    Command::Religion(c6_sim::ReligionOrder::AddBelief {
                        belief: orders::belief(s, &row["key"]).ok_or("unknown belief")?,
                    })
                }
                Signal::CivicCompleted(_) | Signal::GovernmentSlotsChanged => {
                    if row["name"] == "next_civic" && row["civic"] != begin["civic"] {
                        return Err("wrong queue trigger".into());
                    }
                    policy_command(s, actor, &row)?
                }
                _ => return Err(format!("unexpected input {row}").into()),
            };
            actions
                .issue(cmd)
                .map_err(|e| format!("event {} {}: {e:?}", row["event_index"], row["name"]))?;
        }
    }

    fn checked<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.0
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
    fn captured_city(
        &self,
        s: &GameState,
        actor: PlayerId,
        city: CityId,
    ) -> Option<c6_sim::CaptureDisposition> {
        self.checked(self.input().and_then(|row| {
            if row["type_key"] == "CITYCOMMAND_DESTROY"
                && seat(number(&row, "owner")?) == actor
                && let Some(Command::City(CityOrder::ResolveCapture { disposition, .. })) =
                    orders::city(s, actor, city, &row)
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
            if row["name"] == "mission_reply"
                && seat(number(&row, "owner")?) == host
                && seat(number(&row, "target")?) == sender
            {
                match number(&row, "answer")? {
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

pub(super) fn policy_command(s: &GameState, actor: PlayerId, a: &Value) -> Result<Command> {
    use c6_sim::{ProgressionOrder::*, ResearchMode, ResearchSelection};
    Ok(Command::Progression(match a["name"].as_str() {
        Some("government") => SetGovernment {
            government: GovernmentKind::new(number(a, "choice")?.try_into()?),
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
            queue.push(civic(s, &a["key"])?);
            QueueCivic {
                selection: ResearchSelection::Path(queue),
                mode: ResearchMode::Exclusive,
            }
        }
        _ => return Err(format!("unexpected policy input {a}").into()),
    }))
}

fn placement(s: &GameState, actor: PlayerId, a: &Value) -> Result<c6_sim::state::PolicyPlacement> {
    let p = s.players().get(actor).ok_or("policy owner")?;
    let positions = c6_sim::progression::government::policy_positions(s, p);
    let position = *positions
        .get(number(a, "arg")? as usize)
        .ok_or("missing card slot")?;
    let policy = crate::government::card(s.rules(), a["key"].as_str().ok_or("missing policy")?)?;
    Ok(c6_sim::state::PolicyPlacement { policy, position })
}

pub(super) fn civic(s: &GameState, name: &Value) -> Result<CivicKind> {
    orders::civic(s, name.as_str().ok_or("missing civic key")?)
        .ok_or_else(|| "unknown civic".into())
}

pub(super) fn number(row: &Value, field: &str) -> Result<u32> {
    Ok(row[field]
        .as_u64()
        .ok_or_else(|| format!("missing {field}"))?
        .try_into()?)
}
