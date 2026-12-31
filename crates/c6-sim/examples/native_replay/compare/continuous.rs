//! Stop at the first disagreement. Later inputs never overwrite simulated state.
use super::*;
use crate::{opening, rows};
use c6_core::CityId;
use c6_sim::{
    CityOrder, Command, MovementOrder,
    state::{FocusDirective, FocusYield, ProductionItem, QueuePlacement},
};
use std::path::Path;

struct Run {
    sim: Simulator,
    units: HashMap<(PlayerId, u32), UnitId>,
    cities: HashMap<(PlayerId, u32), CityId>,
    deferred: HashMap<UnitId, i64>,
    research: std::collections::VecDeque<(String, u32, u32, usize)>,
    ended: bool,
    retired: bool,
    pending: Option<(u64, UnitId)>,
}

fn number(row: &Value, field: &str) -> Result<u32> {
    Ok(row[field]
        .as_u64()
        .ok_or_else(|| format!("missing {field}"))?
        .try_into()?)
}

impl Run {
    fn sample(&mut self, b: &Value, kind: &str) -> Result<UnitId> {
        let actor = seat(number(b, "owner")?);
        let local = number(b, "id")?;
        let row: Sample = serde_json::from_value(b.clone())?;
        let s = self.sim.state();
        let id = match self.units.get(&(actor, local)) {
            Some(&id) => id,
            None => {
                let mut matches = s.units().iter().filter(|(id, u)| {
                    u.owner == actor
                        && u.plot == crate::plot(b)
                        && s.rules().unit(u.kind).key.eq_ignore_ascii_case(key(kind))
                        && !self.units.values().any(|bound| bound == id)
                });
                let (id, _) = matches.next().ok_or_else(|| {
                    format!(
                        "no {kind} for {actor:?}/{local} at {}, unbound {:?}",
                        crate::plot(b).index(),
                        s.units()
                            .iter()
                            .filter(
                                |(id, u)| u.owner == actor && !self.units.values().any(|x| x == id)
                            )
                            .map(|(_, u)| (&s.rules().unit(u.kind).key, u.plot.index()))
                            .collect::<Vec<_>>()
                    )
                })?;
                if matches.next().is_some() {
                    return Err("ambiguous unit".into());
                }
                self.units.insert((actor, local), id);
                id
            }
        };
        self.check(id, &row)?;
        Ok(id)
    }

    fn check(&self, id: UnitId, row: &Sample) -> Result<()> {
        let got = actual(self.sim.state().units().get(id));
        let want = expected(row);
        let n = if want[0] < 0 { 1 } else { FIELDS.len() };
        for i in 0..n {
            if got[i] != want[i] {
                return Err(format!(
                    "unit {}/{} {} expected {}, got {}",
                    row.owner, row.id, FIELDS[i], want[i], got[i]
                )
                .into());
            }
        }
        Ok(())
    }

    fn cursor(&self, a: &Value) -> Result<()> {
        let cursor = self.sim.state().rng().gameplay;
        if let Some(expected) = a["calls"].as_u64()
            && u64::from(cursor.call_count()) != expected
        {
            return Err(format!("expected {expected} draws, got {}", cursor.call_count()).into());
        }
        Ok(())
    }

    fn issue(&mut self, p: PlayerId, c: Command) -> Result<()> {
        self.sim.execute(p, c).map_err(|e| {
            format!("{e:?} for {p:?}, obligations {:?}", self.sim.obligations(p)).into()
        })
    }
    fn end(&mut self, actor: PlayerId) -> Result<()> {
        if !self.research.is_empty() {
            return Err("missing barbarian research record".into());
        }
        let barbs = seat(63);
        let mut known = self.sim.state().players().get(barbs).unwrap().techs;
        let mut rng = self.sim.state().rng().gameplay;
        // The native AI can leave production empty after clearing a queue.
        let pending = self.sim.obligations(actor);
        let end = if !pending.is_empty()
            && pending
                .iter()
                .all(|o| matches!(o, c6_sim::Obligation::ChooseProduction(_)))
        {
            Command::ForceEndTurn
        } else {
            Command::EndTurn
        };
        self.issue(actor, end)?;
        let s = self.sim.state();
        if s.active_player() != barbs {
            return Ok(());
        }
        // SetTech runs the fallback after each grant, before camp placement.
        // Reconstruct each candidate set from the independently simulated
        // grants. Check all choices, even if the next grant supersedes one.
        let p = s.players().get(barbs).unwrap();
        let mut techs: Vec<_> = s.rules().techs.iter().collect();
        techs.sort_by_key(|t| t.collection_index);
        for t in &techs {
            if !p.has_tech(t.kind) || known.contains(t.kind.index()) {
                continue;
            }
            known.insert(t.kind.index());
            let pool: Vec<_> = techs
                .iter()
                .filter(|d| {
                    let n = s.technology_node(d);
                    n.available(known, false)
                        && (d.era != c6_rules::Era::Future
                            || (s.research().is_some() && p.technology_revealed(d.kind, n)))
                })
                .collect();
            if pool.is_empty() {
                continue;
            }
            let seed = rng.seed();
            let calls = rng.call_count();
            let choice = pool[rng.draw_index(pool.len())];
            self.research
                .push_back((choice.key.clone(), seed, calls, pool.len()));
        }
        if let Some((want, ..)) = self.research.back()
            && p.current_tech.map(|k| &s.rules().tech(k).key) != Some(want)
        {
            return Err("barbarian research outcome".into());
        }
        Ok(())
    }

    fn boundary(&mut self, a: &Value) -> Result<()> {
        let rng = self.sim.state().rng().gameplay;
        let cursor = json!([rng.seed(), rng.call_count()]);
        if a["random"] != cursor {
            return Err(format!("RNG expected {}, got {cursor}", a["random"]).into());
        }
        let units = a["units"].as_array().ok_or("no units")?;
        for u in units {
            self.sample(u, u["unit_key"].as_str().ok_or("unit key")?)?;
        }
        let s = self.sim.state();
        let n = s.units().iter().count();
        if a["unit_count"] != n {
            return Err(format!("expected {} units, got {n}", a["unit_count"]).into());
        }
        let cities = a["cities"].as_array().ok_or("no cities")?;
        for row in cities {
            let (x, y, raw, pop, native): (u32, u32, u32, u16, u32) =
                serde_json::from_value(row.clone())?;
            let pos = coordinate(x, y)?;
            let (id, c) = s
                .cities()
                .iter()
                .find(|(_, c)| c.plot == pos)
                .ok_or_else(|| format!("missing city {row}"))?;
            if c.owner != seat(raw)
                || c.population != pop
                || self
                    .cities
                    .insert((seat(raw), native), id)
                    .is_some_and(|old| old != id)
            {
                return Err(format!(
                    "city {row} has owner {:?} population {}",
                    c.owner, c.population
                )
                .into());
            }
        }
        if cities.len() != s.cities().iter().count() {
            return Err("city count".into());
        }
        Ok(())
    }
    fn extra(&self, f: &Frame) -> Result<()> {
        let s = self.sim.state();
        for sample in &f.units {
            let Some(&(xp, level, stored, _, _, ref earned)) = sample.experience.as_ref() else {
                return Err("missing experience record".into());
            };
            let Some(&id) = self.units.get(&(seat(sample.owner), sample.id)) else {
                return Err("unbound unit".into());
            };
            let u = s.units().get(id).ok_or("unit missing at checkpoint")?;
            let got = (u.xp, u.level, s.unit_grants(id).stored_promotions);
            if got != (xp, level, stored) {
                return Err(format!(
                    "unit {}/{} (XP,level,stored) expected {:?}, got {got:?}",
                    sample.owner,
                    sample.id,
                    (xp, level, stored)
                )
                .into());
            }
            let mut actual: Vec<_> = u
                .promotions
                .iter_ones()
                .map(|i| s.rules().promotions[i].key.clone())
                .collect();
            let mut want: Vec<_> = earned.iter().map(|k| key(k).to_ascii_lowercase()).collect();
            actual.sort();
            want.sort();
            if actual != want {
                return Err(format!(
                    "unit {}/{} promotions expected {want:?}, got {actual:?}",
                    sample.owner, sample.id
                )
                .into());
            }
        }
        let mut balances = BTreeMap::new();
        for (raw, city, item, q8) in f
            .production
            .as_deref()
            .ok_or("missing production inventory")?
        {
            balances.insert(
                (*raw, *city, key(item).to_ascii_lowercase()),
                i64::from(*q8) * 25,
            );
        }
        for &(_, _, raw, _, native, ..) in &f.cities {
            let id = self.cities[&(seat(raw), native)];
            let c = s.cities().get(id).ok_or("lost city")?;
            use ProductionItem::*;
            let r = s.rules();
            for order in c
                .queue
                .iter()
                .chain(&c.suspended)
                .filter(|o| o.has_balance())
            {
                let item = match order.item {
                    Unit(k) | Formation { kind: k, .. } => &r.unit(k).key,
                    Building(k) | RepairBuilding(k) => &r.building(k).key,
                    Wonder { kind, .. } => &r.wonder(kind).key,
                    Project(k) => &r.project(k).key,
                    District { kind, .. } => &r.district(kind).key,
                    RepairDistrict(d) => {
                        &r.district(s.districts().get(d).ok_or("lost district")?.kind)
                            .key
                    }
                };
                let expected = balances
                    .remove(&(raw, native, item.clone()))
                    .unwrap_or_default();
                let got = i64::from(order.progress) * 64 + i64::from(order.fraction);
                if expected != got {
                    return Err(format!(
                        "production {raw}/{native} {item} expected {expected}/6400 got {got}/6400"
                    )
                    .into());
                }
            }
            let (_, _, favor, avoid) = f
                .focus
                .iter()
                .find(|r| r.0 == raw && r.1 == native)
                .copied()
                .unwrap_or_default();
            for y in [
                FocusYield::Food,
                FocusYield::Production,
                FocusYield::Gold,
                FocusYield::Science,
                FocusYield::Culture,
                FocusYield::Faith,
            ] {
                for (directive, mask) in [
                    (FocusDirective::Favor(y), favor),
                    (FocusDirective::Disfavor(y), avoid),
                ] {
                    if c.citizen_focus.contains(directive) != (mask & (1 << y as u8) != 0) {
                        return Err(format!("city {raw}/{native} {directive:?}").into());
                    }
                }
            }
        }
        if !balances.is_empty() {
            return Err(format!("missing production {balances:?}").into());
        }
        Ok(())
    }
    // These NPC decisions have no unit request in the Windows stream.
    // Use only the living scouts, sightings and troops in this simulation.
    fn raids(&mut self) -> Result<()> {
        use c6_sim::RaidOrder::*;
        let actor = seat(63);
        for i in 0..self.sim.state().tribes().len() {
            let t = &self.sim.state().tribes()[i];
            if !t.alive {
                continue;
            }
            let tribe = c6_core::TribeId::new(i as u32);
            if t.report.is_some() {
                let cmd = Command::Raid(DeliverScoutReport { scout: t.scout });
                if self.sim.validate(actor, &cmd).is_ok() {
                    self.issue(actor, cmd)?;
                }
            }
            let s = self.sim.state();
            if s.tribes()[i].raid_target(s.turn()).is_some() {
                let recruits = c6_sim::world::raid_bids(s, actor, tribe);
                self.issue(actor, Command::Raid(MusterRaid { tribe, recruits }))?;
            }
        }
        Ok(())
    }
    fn placement(&self, actor: PlayerId, a: &Value) -> Result<c6_sim::state::PolicyPlacement> {
        let s = self.sim.state();
        let p = s.players().get(actor).ok_or("policy owner")?;
        let positions = c6_sim::progression::government::policy_positions(s, p);
        let position = *positions
            .get(number(a, "arg")? as usize)
            .ok_or("missing card slot")?;
        let policy =
            crate::government::card(s.rules(), a["key"].as_str().ok_or("missing policy")?)?;
        Ok(c6_sim::state::PolicyPlacement { policy, position })
    }

    // XP2 emits the completion report after the AI returns. Associate only
    // the nested policy inputs with their triggering activation. The report
    // remains a check and never grants the civic.
    fn opening_cards(
        &mut self,
        activation: &Value,
        events: &mut std::collections::VecDeque<Value>,
    ) -> Result<()> {
        let actor = seat(number(activation, "owner")?);
        let mut add = Vec::new();
        for (index, e) in events.iter().enumerate() {
            if e["owner"] != activation["owner"] {
                break;
            }
            match e["name"].as_str() {
                Some("slot_policy") if e["choices"].is_null() => {
                    add.push(self.placement(actor, e)?)
                }
                Some("civic_completed") if !add.is_empty() => {
                    let name = key(e["type_key"].as_str().ok_or("missing civic key")?);
                    let civic = self
                        .sim
                        .rules()
                        .civics
                        .iter()
                        .find(|c| c.key.eq_ignore_ascii_case(name))
                        .ok_or("unknown completed civic")?
                        .kind;
                    self.sim.runtime_mut().civic_policies =
                        Some(c6_sim::progression::government::CivicPolicies {
                            player: actor,
                            civic,
                            add,
                        });
                    for n in (0..index).rev() {
                        if events[n]["name"] == "slot_policy" {
                            events.remove(n);
                        }
                    }
                    break;
                }
                Some("research" | "research_completed" | "civic") => {}
                _ if e["kind"] == "grant" => {}
                _ => break,
            }
        }
        Ok(())
    }

    fn step(&mut self, a: &Value) -> Result<()> {
        // EndTurn includes the following activation. Native saves can
        // land between the requests, before the next player's income.
        if a["kind"] == "frame" {
            return self.boundary(a);
        }
        if self.ended {
            if a["name"] != "activate" {
                return Err("expected activation".into());
            }
            self.end(self.sim.state().active_player())?;
            if let Some(edit) = &self.sim.runtime().civic_policies {
                return Err(format!("unconsumed civic policies {edit:?}").into());
            }
            self.ended = false;
        }
        if let Some(draws) = a["choices"].as_array()
            && !(a["owner"] == 63 && a["name"] == "research" && !self.research.is_empty())
        {
            for d in draws {
                let (event, seed, calls, bound): (u64, u32, u32, u32) =
                    serde_json::from_value(d.clone())?;
                let r = self.sim.state().rng().gameplay;
                if (r.seed(), r.call_count()) != (seed, calls) {
                    return Err(format!(
                        "AI draw {event} expected {seed}/{calls}, got {}/{}",
                        r.seed(),
                        r.call_count()
                    )
                    .into());
                }
                self.sim.world_mut().draw_gameplay(bound);
            }
        }
        self.cursor(a)?;
        if a["kind"] == "result" {
            let (event, id) = self.pending.take().ok_or("unexpected unit result")?;
            if a["action"] != event {
                return Err("mispaired result".into());
            }
            if a["after"].is_null() {
                return Err("missing result".into());
            }
            if let Some(&front) = self.deferred.get(&id)
                && (a["after"]["queue"] != 1 || a["after"]["front"] != front)
            {
                return Err("deferred queue disagrees".into());
            }
            if std::mem::take(&mut self.retired)
                && (a["after"]["queue"] != 0 || a["after"]["front"] != -1)
            {
                return Err("expected native operation to retire".into());
            }
            return self.check(id, &serde_json::from_value(a["after"].clone())?);
        }
        if a["kind"] == "unlock" {
            let actor = seat(number(a, "owner")?);
            let player = self.sim.state().players().get(actor).unwrap();
            let r = self.sim.rules();
            let name = key(a["type_key"].as_str().ok_or("missing discovery")?);
            let got = if a["name"] == "civic_completed" {
                r.civics
                    .iter()
                    .any(|d| d.key.eq_ignore_ascii_case(name) && player.has_civic(d.kind))
            } else {
                r.techs
                    .iter()
                    .any(|d| d.key.eq_ignore_ascii_case(name) && player.has_tech(d.kind))
            };
            return if got {
                Ok(())
            } else {
                Err(format!("missing discovery {name}").into())
            };
        }
        if a["kind"] != "action" {
            return Err(format!("unhandled {}", a["kind"]).into());
        }
        let actor = seat(number(a, "owner")?);
        let s = self.sim.state();
        let name = a["name"].as_str().ok_or("no name")?;
        let player = s.players().get(actor).ok_or("missing player")?;
        // start_roster_player completes an empty Free Cities activation
        // internally once both research queues are occupied.
        let empty_minor = actor == seat(62)
            && s.active_player() == seat(63)
            && player.units.is_empty()
            && player.cities.is_empty()
            && player.current_civic.is_some()
            && player.current_tech.is_some();
        if (actor != s.active_player() && !empty_minor) || a["turn"] != s.turn() {
            return Err(format!(
                "expected {:?} on {}, got {:?} on {}",
                actor,
                a["turn"],
                s.active_player(),
                s.turn()
            )
            .into());
        }
        // civic_selected can report progress on the current civic. Reissuing
        // it would incorrectly replace the rest of the research path.
        if name == "civic"
            && player.current_civic.is_some_and(|k| {
                s.rules()
                    .civic(k)
                    .key
                    .eq_ignore_ascii_case(key(a["key"].as_str().unwrap()))
            })
        {
            return Ok(());
        }
        if empty_minor {
            return match name {
                "activate" | "deactivate" => Ok(()),
                _ => Err("unexpected Free Cities input".into()),
            };
        }
        if actor == seat(63) && matches!(name, "activate" | "deactivate") {
            self.raids()?;
            self.ended = name == "deactivate";
            return Ok(());
        }
        match name {
            "activate" => Ok(()),
            "cancel_move" => {
                let unit = *self
                    .units
                    .get(&(actor, number(a, "unit")?))
                    .ok_or("unknown cancellation")?;
                self.issue(actor, Command::Movement(MovementOrder::Cancel { unit }))
            }
            "deactivate" => {
                // XP2 can inline the next civic selection. Replay the
                // controller's recorded queue through the normal order.
                if let Some(queue) = a["civic_queue"].as_array() {
                    let chosen = queue
                        .iter()
                        .map(|v| {
                            let name = key(v.as_str().ok_or("civic key")?);
                            s.rules()
                                .civics
                                .iter()
                                .find(|d| d.key.eq_ignore_ascii_case(name))
                                .map(|d| d.kind)
                                .ok_or("unknown civic")
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    let current = player.civic_queue().collect::<Vec<_>>();
                    if chosen != current {
                        if let [civic] = chosen.as_slice()
                            && current.is_empty()
                        {
                            self.issue(
                                actor,
                                Command::Progression(c6_sim::ProgressionOrder::ChooseCivic {
                                    civic: *civic,
                                }),
                            )?;
                        } else {
                            return Err(format!("civic choices {chosen:?} vs {current:?}").into());
                        }
                    }
                }
                self.ended = true;
                Ok(())
            }
            "research" if actor == seat(63) && !self.research.is_empty() => {
                let (choice, seed, calls, bound) = self.research.pop_front().unwrap();
                let expected = json!([[a["event_index"], seed, calls, bound]]);
                if a["choices"] != expected
                    || !key(a["key"].as_str().unwrap()).eq_ignore_ascii_case(&choice)
                {
                    return Err(format!(
                        "predicted {choice} {expected}, recorded {} {}",
                        a["key"], a["choices"]
                    )
                    .into());
                }
                Ok(())
            }
            "city_command" if a["type_key"] == "CITYCOMMAND_SET_FOCUS" => {
                let city = *self
                    .cities
                    .get(&(actor, number(a, "city")?))
                    .ok_or("unknown focus city")?;
                // SetFocus v1, zero modifiers, directive Favor, yield Food.
                let enabled = match a["parameters"]["wire"].as_str() {
                    Some("0100000000000000000000000000000001") => true,
                    Some("0100000000000000000000000000000000") => false,
                    _ => return Err("unknown focus parameters".into()),
                };
                self.issue(
                    actor,
                    Command::City(CityOrder::SetCitizenFocus {
                        city,
                        directive: FocusDirective::Favor(FocusYield::Food),
                        enabled,
                    }),
                )
            }
            "envoy" => self.issue(
                actor,
                Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy {
                    city_state: seat(number(a, "choice")?),
                }),
            ),
            "slot_policy" => {
                let placement = self.placement(actor, a)?;
                self.issue(
                    actor,
                    Command::Progression(c6_sim::ProgressionOrder::EditPolicySlots {
                        clear: vec![],
                        add: vec![placement],
                    }),
                )
            }
            "production_clear" => {
                let city = *self
                    .cities
                    .get(&(actor, number(a, "city")?))
                    .ok_or("unknown city")?;
                for index in (0..s.cities().get(city).ok_or("lost city")?.queue.len()).rev() {
                    self.issue(
                        actor,
                        Command::City(CityOrder::CancelProduction { city, index }),
                    )?;
                }
                Ok(())
            }
            "civic" | "research" => self.issue(
                actor,
                orders::research(&self.sim, a).ok_or("unknown research")?,
            ),
            "unit_operation" | "unit_command" | "finish_moves" => {
                if self.pending.is_some() {
                    return Err("unfinished request".into());
                }
                let id = self.sample(
                    &a["before"],
                    a["unit_key"].as_str().ok_or("missing unit type")?,
                )?;
                self.pending = Some((a["event_index"].as_u64().unwrap(), id));
                if let Some(front) = self.deferred.remove(&id) {
                    if a["before"]["queue"] != 1
                        || a["before"]["front"] != front
                        || a["append"] != 0
                    {
                        return Err("expected a replacement of the deferred order".into());
                    }
                }
                // The native controller queues these requests without
                // starting them when movement is spent. Require replacement
                // before dispatch and check the queue on both sides.
                if a["before"]["moves"] == 0
                    && a["append"] == 0
                    && matches!(
                        a["type_key"].as_str(),
                        Some("UNITOPERATION_FOUND_CITY" | "UNITOPERATION_SWAP_UNITS")
                    )
                {
                    self.deferred
                        .insert(id, a["handler"].as_i64().ok_or("missing handler")?);
                    return Ok(());
                }
                // XP2 MoveTo::CheckComplete immediately retires this request.
                // A replacement with a previous order or spent movement can
                // have queue effects and must still go through dispatch.
                if a["type_key"] == "UNITOPERATION_MOVE_TO"
                    && a["append"] == 0
                    && a["before"]["moves"] == number(&a["before"], "max_moves")? * 256
                    && crate::plot(&a["before"]) == crate::plot(&a["parameters"])
                    && !self
                        .sim
                        .state()
                        .units()
                        .get(id)
                        .unwrap()
                        .has_pending_operation()
                {
                    self.retired = true;
                    return Ok(());
                }
                if a["type_key"] == "UNITOPERATION_FORTIFY"
                    && a["before"]["fortify"] == 2
                    && a["before"]["activity"] == "d0aed661"
                    && a["before"]["queue"] == 0
                {
                    self.retired = true;
                    return Ok(());
                }
                let order = orders::unit(&self.sim, id, a).ok_or("unsupported unit order")?;
                match self.sim.execute(actor, order) {
                    Ok(()) => Ok(()),
                    // The tactical controller probes SwapUnits before a move.
                    // Replacing an existing route cancels it even when
                    // the swap handler retires without a Start call.
                    Err(c6_sim::CommandError::Move(ref reason))
                        if reason == "InvalidSwap"
                            && a["type_key"] == "UNITOPERATION_SWAP_UNITS"
                            && a["append"] == 0
                            && a["before"]["moves"] != 0 =>
                    {
                        if self
                            .sim
                            .state()
                            .units()
                            .get(id)
                            .unwrap()
                            .has_pending_operation()
                        {
                            self.issue(
                                actor,
                                Command::Movement(MovementOrder::Cancel { unit: id }),
                            )?;
                        }
                        self.retired = true;
                        Ok(())
                    }
                    // The AI also submits unavailable builder actions and
                    // fortify probes. Require retirement without Start.
                    Err(c6_sim::CommandError::Rule(ref reason))
                        if matches!(
                            (reason.as_str(), a["type_key"].as_str()),
                            (
                                "missing harvest technology",
                                Some(
                                    "UNITOPERATION_REMOVE_FEATURE"
                                        | "UNITOPERATION_HARVEST_RESOURCE"
                                )
                            ) | ("unit cannot take this order", Some("UNITOPERATION_FORTIFY"))
                        ) && a["before"]["queue"] == 0
                            && a["before"]["moves"] != 0 =>
                    {
                        self.retired = true;
                        Ok(())
                    }
                    Err(e) => Err(format!("{e:?}").into()),
                }
            }
            "city_operation" if a["type_key"] == "CITYOPERATION_BUILD" => {
                let local = number(a, "city")?;
                let city = match self.cities.get(&(actor, local)) {
                    Some(&id) => id,
                    None => {
                        let mut new = s.cities().iter().filter(|(id, c)| {
                            c.owner == actor && !self.cities.values().any(|v| v == id)
                        });
                        let (id, _) = new.next().ok_or("missing city")?;
                        if new.next().is_some() {
                            return Err("ambiguous city".into());
                        }
                        self.cities.insert((actor, local), id);
                        id
                    }
                };
                let name = a["parameters"]["item"].as_str().ok_or("unknown build")?;
                let r = self.sim.rules();
                let item = if name.starts_with("UNIT_") {
                    ProductionItem::Unit(
                        r.units
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .ok_or("unit")?
                            .kind,
                    )
                } else if let Some(wonder) = r.wonders.iter().find(|w| {
                    w.key.eq_ignore_ascii_case(key(name)) && name.starts_with("BUILDING_")
                }) {
                    ProductionItem::Wonder {
                        kind: wonder.kind,
                        plot: crate::plot(&a["parameters"]),
                    }
                } else if name.starts_with("DISTRICT_") {
                    let district = r
                        .districts
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or("unknown district")?;
                    ProductionItem::District {
                        kind: district.kind,
                        plot: crate::plot(&a["parameters"]),
                    }
                } else {
                    ProductionItem::Building(
                        r.buildings
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .ok_or("building")?
                            .kind,
                    )
                };
                self.issue(
                    actor,
                    Command::City(CityOrder::Produce {
                        city,
                        item,
                        placement: QueuePlacement::Exclusive,
                    }),
                )
            }
            _ => Err("unsupported request".into()),
        }
    }
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let path = args.next().ok_or("--from-start RUN")?;
    let mut rows = rows::<Value>(&Path::new(&path).join("game.jsonl"))?;
    let header = rows.next().ok_or("no header")??;
    let start = rows.next().ok_or("no opening")??;
    let boundary = args
        .next()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(&path).join("boundaries.jsonl"));
    let mut saves = crate::rows::<Value>(&boundary)?;
    if saves.next().ok_or("missing boundary header")?? != header {
        return Err("wrong boundary header".into());
    }
    let mut checkpoint = |seen: &Value, run: &Run| -> Result<()> {
        let f: Frame = serde_json::from_value(saves.next().ok_or("missing boundary")??)?;
        if seen["event_index"] != f.event_index || seen["file"] != f.file {
            return Err("wrong save".into());
        }
        run.extra(&f)
    };
    let mut run = Run {
        sim: opening::load(&header, &start)?,
        units: HashMap::new(),
        cities: HashMap::new(),
        pending: None,
        ended: false,
        retired: false,
        research: Default::default(),
        deferred: HashMap::new(),
    };
    for u in start["units"].as_array().ok_or("missing roster")? {
        run.sample(u, u["unit_key"].as_str().unwrap())?;
    }
    if run.units.len() != run.sim.state().units().iter().count() {
        return Err("opening roster mismatch".into());
    }
    let mut calls = crate::rows::<Call>(&Path::new(&path).join("units.jsonl"))?.peekable();
    checkpoint(&start, &run)?;
    let mut rows = rows.peekable();
    let mut events = std::collections::VecDeque::new();
    let mut i = 0;
    while let Some(row) = events.pop_front().map(Ok).or_else(|| rows.next()) {
        let a: Value = row?;
        i += 1;
        if a["name"] == "activate" && a["owner"].as_u64().is_some_and(|p| p < 6) {
            while let Some(row) = rows.next_if(|r| r.as_ref().is_ok_and(|v| v["step"] == a["step"]))
            {
                events.push_back(row?);
            }
            run.opening_cards(&a, &mut events)?;
        }
        let kind = a["type_key"]
            .as_str()
            .or_else(|| a["name"].as_str())
            .or_else(|| a["kind"].as_str())
            .unwrap();
        if a["kind"] == "result" {
            let mut paired = false;
            while let Some(c) = calls.next_if(|c| {
                c.as_ref().is_err()
                    || c.as_ref().unwrap().result_index <= a["event_index"].as_u64().unwrap()
            }) {
                let c = c?;
                if c.event_index == a["action"].as_u64().unwrap() {
                    paired = true;
                }
                if c.parent_action == a["action"].as_u64()
                    && c.name == "unit_start"
                    && (run.retired
                        || run
                            .pending
                            .is_some_and(|(_, id)| run.deferred.contains_key(&id)))
                {
                    return Err(format!("native executed retired request {}", a["action"]).into());
                }
            }
            if !paired {
                return Err(format!("missing unit log for {}", a["action"]).into());
            }
        }
        if let Err(e) = run.step(&a).and_then(|()| {
            if a["kind"] == "frame" {
                checkpoint(&a, &run)
            } else {
                Ok(())
            }
        }) {
            return Err(format!(
                "seed {} after {i} rows, turn {} step {} event {} {kind}: {e}",
                header["seed"], a["turn"], a["step"], a["event_index"]
            )
            .into());
        }
    }
    Err("no terminal result".into())
}
