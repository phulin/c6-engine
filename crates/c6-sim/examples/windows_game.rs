//! Consume one recording on a single Simulator. Never resynchronize from a later frame.
use c6_core::BuildingKind;
#[path = "windows_game/deals.rs"]
mod deals;
#[path = "windows_game/governors.rs"]
mod governors;
#[path = "windows_game/opening.rs"]
mod opening;
#[path = "windows_game/raids.rs"]
mod raids;
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_sim::movement::search::MovementPolicy as Policy;
use c6_sim::state::ProductionItem;
use c6_sim::{CityOrder, Command, MovementOrder as Move, ProgressionOrder, Simulator, UnitOrder};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap},
    io::{BufRead, BufReader},
};
type Check<T> = Result<T, String>;
fn num(v: &Value) -> u32 {
    v.as_u64().unwrap().try_into().unwrap()
}
fn belief_id(r: &c6_rules::CompiledRules, value: &Value) -> Check<c6_core::BeliefId> {
    let key = value
        .as_str()
        .and_then(|v| v.strip_prefix("BELIEF_"))
        .ok_or("missing belief key")?;
    r.beliefs
        .iter()
        .find(|b| b.key.eq_ignore_ascii_case(key))
        .map(|b| b.id)
        .ok_or_else(|| format!("unknown belief {key}"))
}
fn plot(v: &Value) -> PlotId {
    coordinates(&v["x"], &v["y"])
}
fn coordinates(x: &Value, y: &Value) -> PlotId {
    let (x, y) = (num(x), num(y));
    assert!(x < 74 && y < 46);
    PlotId::new(y * 74 + x)
}
// XP2's three city wall types retain their database names in build
// and purchase requests (Standard seed 44, 183853).
fn building_kind(rules: &c6_rules::CompiledRules, key: &str) -> Option<c6_core::BuildingKind> {
    let key = match key {
        "WALLS" => "ancient_walls",
        "CASTLE" => "medieval_walls",
        "STAR_FORT" => "renaissance_walls",
        other => other,
    };
    rules
        .buildings
        .iter()
        .find(|d| d.key.eq_ignore_ascii_case(key))
        .map(|d| d.kind)
}
fn individual(key: &Value) -> Check<c6_rules::great_people::IndividualId> {
    // The Windows database index depends on the installed content.
    // Resolve the individual by the Type recorded from that catalog.
    let key = key
        .as_str()
        .and_then(|s| s.strip_prefix("GREAT_PERSON_INDIVIDUAL_"))
        .ok_or("missing individual")?;
    let (person, _) = c6_rules::great_people::individuals()
        .find(|(_, p)| p.key.eq_ignore_ascii_case(key))
        .ok_or_else(|| format!("unknown individual {key}"))?;
    Ok(person)
}
fn patronage(a: &Value) -> Check<Command> {
    use c6_sim::progression::great_people::{Currency, Order};
    let person = individual(&a["person"])?;
    let currency = match a["fields"]["2b8aba02"].as_u64() {
        Some(2) => Currency::Gold,
        Some(5) => Currency::Faith,
        _ => return Err("invalid patronage currency".into()),
    };
    Ok(Command::GreatPerson(Order::Patronize(person, currency)))
}
// XP2 sends both Keep (Standard 266247) and Raze (387827) through
// CITYCOMMAND_DESTROY inside the capturing move.
fn capture_disposition(wire: &Value) -> Check<c6_sim::CaptureDisposition> {
    match wire.as_str() {
        Some("010000000000000002000000") => Ok(c6_sim::CaptureDisposition::Keep),
        Some("010000000000000003000000") => Ok(c6_sim::CaptureDisposition::Raze),
        _ => Err(format!("unknown capture disposition {wire}")),
    }
}
fn seat(n: u32) -> PlayerId {
    PlayerId::new(match n {
        63 => 15,
        62 => 16,
        n => n,
    })
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Swap(PlotId),
    Other(i64),
}

impl Waiting {
    fn request(a: &Value) -> Self {
        match a["handler"].as_i64().unwrap() {
            49 => Self::Swap(plot(&a["parameters"])),
            handler => Self::Other(handler),
        }
    }

    // A spent unit can hold an out-of-reach swap through FinishMoves.
    // At the next activation a swap still requires an adjacent target
    // (Standard seed 44, 95698 and 565333). It never paths to the tile.
    fn retain_on_activation(
        self,
        state: &c6_sim::state::GameState,
        actor: PlayerId,
        id: UnitId,
    ) -> bool {
        match self {
            Self::Swap(to) => state.units().get(id).is_some_and(|u| {
                u.owner != actor || state.board().geometry().is_adjacent(u.plot, to)
            }),
            Self::Other(_) => true,
        }
    }

    fn handler(self) -> i64 {
        match self {
            Self::Swap(_) => 49,
            Self::Other(handler) => handler,
        }
    }
}

struct Game {
    sim: Simulator,
    units: HashMap<(PlayerId, u32), UnitId>,
    cities: HashMap<(PlayerId, u32), CityId>,
    orders: usize,
    ai: usize,
    waiting: HashMap<UnitId, Waiting>,
    previous_camps: Value,
    new_musters: BTreeSet<PlotId>,
    confirmed_recruits: BTreeSet<UnitId>,
    results: usize,
    frames: u32,
    terminal: bool,
    ended: bool,
    late_votes: HashMap<PlayerId, c6_core::CivicKind>,
    pantheon: Option<PlayerId>,
    boosts_before_activation: c6_core::BitMask128,
    last: Option<(UnitId, Value)>,
    fallen_attack: Option<(UnitId, Value)>,
    mission_without_order: BTreeSet<UnitId>,
    minor_peace: BTreeSet<(PlayerId, PlayerId)>,
    minor_wars: Vec<(PlayerId, PlayerId)>,
}
impl Game {
    fn new(sim: Simulator) -> Self {
        Self {
            sim,
            units: HashMap::new(),
            cities: HashMap::new(),
            orders: 0,
            last: None,
            fallen_attack: None,
            mission_without_order: BTreeSet::new(),
            minor_peace: BTreeSet::new(),
            minor_wars: Vec::new(),
            ai: 0,
            waiting: HashMap::new(),
            previous_camps: Value::Null,
            new_musters: BTreeSet::new(),
            confirmed_recruits: BTreeSet::new(),
            results: 0,
            frames: 0,
            terminal: false,
            ended: false,
            late_votes: HashMap::new(),
            pantheon: None,
            boosts_before_activation: Default::default(),
        }
    }

    // Windows identifiers are local to the owner. An order can precede
    // the first save after foundation. Bind only an unambiguous new city,
    // then verify the association against the saved coordinates.
    fn city(&mut self, actor: PlayerId, raw: u32, location: Option<PlotId>) -> Check<CityId> {
        let s = self.sim.state();
        let key = (actor, raw);
        let mut matches = s.cities().iter().filter(|(id, c)| {
            c.owner == actor
                && location.is_none_or(|p| p == c.plot)
                && self.cities.get(&key).map_or_else(
                    || !self.cities.values().any(|other| other == id),
                    |bound| bound == id,
                )
        });
        let Some((id, _)) = matches.next() else {
            return Err(format!("unmatched city {actor:?}/{raw} at {location:?}"));
        };
        if matches.next().is_some() {
            return Err(format!("ambiguous city {actor:?}/{raw}"));
        }
        self.cities.insert(key, id);
        Ok(id)
    }
    fn unit(&mut self, b: &Value, key: &str) -> Check<UnitId> {
        let actor = seat(num(&b["owner"]));
        let id = num(&b["id"]);
        if let Some(&unit) = self.units.get(&(actor, id)) {
            let u = self
                .sim
                .state()
                .units()
                .get(unit)
                .ok_or_else(|| format!("missing {unit:?}"))?;
            if u.owner != actor
                || !self
                    .sim
                    .rules()
                    .unit(u.kind)
                    .key
                    .eq_ignore_ascii_case(key.strip_prefix("UNIT_").ok_or("invalid unit type")?)
            {
                return Err(format!(
                    "expected {actor:?} {key}, got {:?} {}",
                    u.owner,
                    self.sim.rules().unit(u.kind).key
                ));
            }
            return Ok(unit);
        }
        let mut candidates = self.sim.state().units().iter().filter(|(sid, u)| {
            u.owner == actor
                && u.plot == plot(b)
                && self
                    .sim
                    .rules()
                    .unit(u.kind)
                    .key
                    .eq_ignore_ascii_case(key.strip_prefix("UNIT_").unwrap())
                && !self.units.values().any(|s| s == sid)
        });
        let Some((mut unit, first)) = candidates.next() else {
            return Err(format!(
                "cannot bind {key} {actor:?}/{id} at {:?}, own units {:?}",
                plot(b),
                self.sim
                    .state()
                    .units()
                    .iter()
                    .filter(|(_, u)| u.owner == actor)
                    .map(|(_, u)| (&self.sim.rules().unit(u.kind).key, u.plot.index()))
                    .collect::<Vec<_>>()
            ));
        };
        if let Some((other, second)) = candidates.next() {
            // A single training order can deliver two identical units on
            // one tile (Standard 166889, 166917). Bind in production order
            // only when the two copies are otherwise indistinguishable.
            let state = self.sim.state();
            let reports = &state.players().get(actor).unwrap().training_reports;
            let pair = reports.windows(2).find(|pair| {
                let (city, kind, a) = pair[0];
                let (next_city, next_kind, b) = pair[1];
                city == next_city
                    && kind == next_kind
                    && ((a, b) == (unit, other) || (a, b) == (other, unit))
            });
            let mut copy = *second;
            copy.id = unit;
            if let Some(pair) = pair
                && candidates.next().is_none()
                && *first == copy
                && state.unit_grants(unit) == state.unit_grants(other)
            {
                unit = pair[0].2;
            } else {
                return Err(format!("ambiguous {key} at {:?}", plot(b)));
            }
        }
        self.units.insert((actor, id), unit);
        Ok(unit)
    }
    fn check_unit(&self, id: UnitId, b: &Value) -> Check<()> {
        self.check_unit_at(id, b, false)
    }
    fn check_unit_at(&self, id: UnitId, b: &Value, before_finish: bool) -> Check<()> {
        let Some(u) = self.sim.state().units().get(id) else {
            return if b.is_null() || b["x"] == -9999 {
                Ok(())
            } else {
                Err(format!("missing {id:?}"))
            };
        };
        use c6_sim::state::StandingOrder as Order;
        let state = self.sim.state();
        let rules = self.sim.rules();
        // A live trade route owns the trader's order until it returns.
        let trading = rules.unit(u.kind).flags.is_trader
            && state
                .trade_routes()
                .iter()
                .any(|(_, route)| route.trader_unit == id);
        let activity = if trading
            || (self.mission_without_order.contains(&id) && u.standing_order == Order::None)
        {
            "490cc8e1"
        } else {
            match u.standing_order {
                Order::None | Order::QueuedFortify | Order::QueuedMoveTo { .. } => "6b25012e",
                Order::Skip
                | Order::HeldFortify
                | Order::HeldMoveTo { .. }
                | Order::HeldRangeAttack { .. } => "047c048b",
                Order::Fortify if !u.has_pending_operation() => "d0aed661",
                Order::Sentry => "d0aed661",
                Order::Fortify | Order::MoveTo { .. } => "490cc8e1",
                other => return Err(format!("untranslated standing order {other:?}")),
            }
        };
        if b["activity"] != activity {
            return Err(format!(
                "{id:?} activity {}, got {activity} ({:?} at {:?}, {} moves left in 256ths)",
                b["activity"],
                u.standing_order,
                u.plot,
                u.movement.q8()
            ));
        }
        if b["queue"].is_number() {
            let front = self
                .waiting
                .get(&id)
                .copied()
                .map(Waiting::handler)
                .unwrap_or_else(|| match u.standing_order {
                    _ if trading => 18,
                    Order::MoveTo { .. }
                    | Order::HeldMoveTo { .. }
                    | Order::QueuedMoveTo { .. } => 19,
                    Order::HeldRangeAttack { .. } => 26,
                    Order::Fortify | Order::HeldFortify | Order::QueuedFortify
                        if u.has_pending_operation() =>
                    {
                        12
                    }
                    _ => -1,
                });
            if b["queue"] != i64::from(front >= 0) || b["front"] != front {
                return Err(format!(
                    "{id:?} expected pending order {}, got {front}",
                    b["front"]
                ));
            }
        }
        if b["max_moves"].is_number() {
            let moves = c6_sim::movement::individual_movement(rules, state, u).q8() / 256;
            let attacks = c6_sim::combat::attacks_per_turn(rules, state, u);
            if b["max_moves"] != moves || b["max_attacks"] != attacks {
                return Err(format!(
                    "{id:?} expected limits {}/{}, got {moves}/{attacks}",
                    b["max_moves"], b["max_attacks"]
                ));
            }
        }
        let c = self.sim.state().board().geometry().coord(u.plot);
        let actual = [
            c.x as i64,
            c.y as i64,
            (100 - u.hp) as i64,
            i64::from(
                if before_finish {
                    u.movement_start
                } else {
                    u.movement
                }
                .q8(),
            ),
            u.attacks_remaining as i64,
            u.fortified_turns as i64,
            u.embarked as i64,
        ];
        let expected = [
            "x", "y", "damage", "moves", "attacks", "fortify", "embarked",
        ]
        .map(|k| b[k].as_i64().unwrap_or(-1));
        if actual != expected {
            return Err(format!(
                "{id:?} expected {expected:?}, got {actual:?} {:?}",
                u.standing_order
            ));
        }
        Ok(())
    }
    // Losing suzerainty returns a levy one unit at a time. ChangeOwner
    // finishes each replacement after its sight can trigger a quest
    // (Standard seed 44, envoy 155232, fifth placement 155308).
    fn returned_unit(
        &mut self,
        prior: &c6_sim::state::GameState,
        index: usize,
        request: Value,
        result: &Value,
    ) -> Check<()> {
        let before = &request["before"];
        let id = self.unit(
            before,
            request["unit_key"].as_str().ok_or("missing unit type")?,
        )?;
        let sim = &self.sim;
        let city_state = seat(num(&before["owner"]));
        let commander = prior
            .suzerain(city_state)
            .ok_or("levy without a suzerain")?;
        let levies = prior.diplomacy().levies();
        let cohort = |l: &c6_sim::state::diplomacy::Levy| {
            l.commander == commander && l.city_state == city_state
        };
        // Re-run the envoy order with just the first n returning units.
        // Each placement can reveal land and consume quest draws.
        let members: Vec<_> = prior
            .players()
            .get(commander)
            .unwrap()
            .units_in_slot_order()
            .filter(|u| levies.iter().any(|l| cohort(l) && l.units.contains(u)))
            .collect();
        if index >= members.len() || prior.units().get(id).is_some() {
            return Err("unexpected replacement".into());
        }
        let mut partial = Simulator::from_snapshot(prior.clone());
        for i in (0..levies.len()).rev().filter(|&i| cohort(&levies[i])) {
            let mut w = partial.world_mut();
            let mut levy = w.remove_levy(i);
            levy.units.retain(|u| members[..=index].contains(u));
            w.add_levy(levy);
        }
        partial
            .execute(
                prior.active_player(),
                Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy { city_state }),
            )
            .map_err(|e| format!("{e:?}"))?;
        let arrived: Vec<_> = partial
            .state()
            .units()
            .iter()
            .filter(|(id, u)| u.owner == city_state && prior.units().get(*id).is_none())
            .map(|(id, _)| id)
            .collect();
        if arrived.len() != index + 1 || !arrived.contains(&id) {
            return Err(format!("missing replacement for {id:?}"));
        }
        let calls = partial.state().rng().gameplay.call_count();
        for row in [&request, result] {
            if row["calls"] != calls || !row["choices"].is_null() {
                return Err(format!(
                    "event {} expected {} draws at levy return, got {calls}",
                    row["event_index"], row["calls"]
                ));
            }
        }
        let unit = sim.state().units().get(id).unwrap();
        if self.last.is_some() || result["kind"] != "result" || unit.movement.q8() != 0 {
            return Err("unexpected levy return".into());
        }
        self.check_unit_at(id, before, true)?;
        self.last = Some((id, request));
        self.step(result)
    }
    fn check(&mut self, f: &Value) -> Check<()> {
        self.frames += 1;
        self.terminal = f["terminal"] == true;
        let s = self.sim.state();
        let mut cities: Vec<_> = s
            .cities()
            .iter()
            .map(|(_, c)| {
                let p = s.board().geometry().coord(c.plot);
                [
                    i64::from(p.x),
                    i64::from(p.y),
                    match c.owner.index() {
                        15 => 63,
                        16 => 62,
                        n => n as i64,
                    },
                    i64::from(c.population),
                ]
            })
            .collect();
        cities.sort();
        if std::env::var_os("C6_CULTURE").is_some() {
            for owner in 0..15 {
                let p = s.players().get(seat(owner)).unwrap();
                eprintln!(
                    "culture {} {} {:?} {:?} {} {:?} {:?}",
                    s.turn(),
                    owner,
                    p.current_civic,
                    &p.civic_progress[..6],
                    p.culture_overflow,
                    p.civics,
                    p.civic_boosts
                );
            }
        }
        let expected_land: BTreeSet<_> = f["land"]
            .as_array()
            .ok_or("missing tile ownership")?
            .iter()
            .map(|v| (num(&v[0]), seat(num(&v[1])).index()))
            .collect();
        let land: BTreeSet<_> = (0..74 * 46)
            .filter_map(|i| s.board().owner(PlotId::new(i)).map(|o| (i, o.index())))
            .collect();
        if land != expected_land {
            return Err(format!(
                "tile ownership differs (plot, seat), Windows {:?}, simulator {:?}",
                expected_land.difference(&land).take(10).collect::<Vec<_>>(),
                land.difference(&expected_land).take(10).collect::<Vec<_>>()
            ));
        }
        let rng = s.rng().gameplay;
        if s.turn() != num(&f["turn"])
            || serde_json::json!(cities)
                != serde_json::json!(
                    f["cities"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|r| &r.as_array().unwrap()[..4])
                        .collect::<Vec<_>>()
                )
        {
            return Err(format!("cities {cities:?}, expected {}", f["cities"]));
        }
        for c in f["cities"].as_array().unwrap() {
            let location = PlotId::new(num(&c[0]) + 74 * num(&c[1]));
            self.city(seat(num(&c[2])), num(&c[4]), Some(location))?;
        }
        let mut seen = BTreeSet::new();
        for u in f["units"].as_array().unwrap() {
            // XP2 keeps a slot until delayed destruction. This includes
            // lethal hits (Online 30897) and the builder's last charge
            // (Online 49751). Require a known unit absent from the sim.
            if u["x"] == -9999 && u["y"] == -9999 {
                let key = (seat(num(&u["owner"])), num(&u["id"]));
                let id = self
                    .units
                    .get(&key)
                    .ok_or_else(|| format!("unknown removed unit {key:?}"))?;
                if self.sim.state().units().get(*id).is_some() {
                    return Err(format!("removed unit {key:?} still present"));
                }
                continue;
            }
            let id = self.unit(u, u["unit_key"].as_str().unwrap())?;
            self.check_unit(id, u)?;
            if !seen.insert(id.index()) {
                return Err(format!("duplicate {id:?}"));
            }
        }
        if seen.len() != self.sim.state().units().iter().count() {
            let extra = self
                .sim
                .state()
                .units()
                .iter()
                .filter(|(id, _)| !seen.contains(&id.index()))
                .map(|(id, u)| (id, u.owner, &self.sim.rules().unit(u.kind).key, u.plot))
                .collect::<Vec<_>>();
            return Err(format!(
                "extra units {extra:?}, draws {} vs {}",
                rng.call_count(),
                f["random"][1]
            ));
        }
        if f["turn"] != 1
            && (rng.call_count() != num(&f["random"][1]) || rng.seed() != num(&f["random"][0]))
        {
            return Err(format!(
                "expected seed and count {}, got [{},{}]",
                f["random"],
                rng.seed(),
                rng.call_count()
            ));
        }
        println!(
            "Checked turn {} at event {} after {} commands and {} unit results. {} cities, {} units, {} random draws in save.",
            f["turn"],
            f["event_index"],
            self.orders,
            self.results,
            cities.len(),
            seen.len(),
            f["random"][1]
        );
        Ok(())
    }
    // SwapUnits::Start clears both formations before placement, including
    // requests held outside the simulator (Standard seed 44, 147125 queued
    // on the target, cleared at 151801 during swap 151789).
    fn clear_swap_requests(&mut self, first: UnitId, second: UnitId) {
        for unit in [first, second] {
            for member in self.sim.state().escort_group(unit).members() {
                self.waiting.remove(&member);
                self.mission_without_order.remove(&member);
            }
        }
    }
    fn issue(&mut self, actor: PlayerId, cmd: Command) -> Check<()> {
        if std::env::var_os("C6_VERBOSE").is_some() {
            println!(
                "{} {actor:?} {cmd:?} draws {}",
                self.sim.state().turn(),
                self.sim.state().rng().gameplay.call_count()
            );
        }
        // Combat and disasters also interrupt requests still waiting outside
        // the engine. Standard 43's spearman queues a move at 185850, takes
        // flood damage at 189374 and has no order before restoring moves.
        let pending: Vec<_> = self
            .waiting
            .keys()
            .filter_map(|&id| {
                let u = self.sim.state().units().get(id)?;
                Some((id, u.hp))
            })
            .collect();
        // The upgrade copies mission activity but leaves the old path
        // behind (Standard seed 46, 81803 and the next order at 85141).
        let moving_upgrade = matches!(cmd, Command::Unit(UnitOrder::UpgradeUnit { unit })
            if self.mission_without_order.contains(&unit)
                || self.sim.state().units().get(unit).is_some_and(|u|
                    matches!(u.standing_order, c6_sim::state::StandingOrder::MoveTo { .. })));
        let reviewing = matches!(
            self.sim.state().phase(),
            c6_sim::state::Phase::PolicyReview { .. }
        );
        let report = self.sim.trace_decision(actor, cmd.clone()).map_err(|e| {
            format!(
                "{actor:?} {cmd:?}: {e:?}, obligations {:?}",
                self.sim.obligations(actor)
            )
        })?;
        for event in &report {
            match event {
                c6_sim::Observation::UnitUpgraded {
                    previous,
                    replacement,
                } if moving_upgrade => {
                    self.mission_without_order.remove(previous);
                    self.mission_without_order.insert(*replacement);
                }
                // Loyalty transfers preserve CityId but replace the Windows
                // owner-local key. Standard 43, 219237 orders walls for a
                // Free City before its first save under the new owner.
                c6_sim::Observation::CityRebelled {
                    city,
                    previous_owner,
                    ..
                } => {
                    self.cities
                        .retain(|(owner, _), id| owner != previous_owner || id != city);
                }
                _ => {}
            }
        }
        if report.iter().any(|e| {
            matches!(
                e,
                c6_sim::Observation::CombatResolved { .. } | c6_sim::Observation::Disaster(_)
            )
        }) {
            for (id, hp) in pending {
                if self.sim.state().units().get(id).is_none_or(|u| u.hp < hp) {
                    self.waiting.remove(&id);
                }
            }
        }
        if std::env::var_os("C6_EVENTS").is_some() {
            println!("{:?}", report);
        }
        self.orders += usize::from(!matches!(cmd, Command::FinishPolicyReview));
        if !reviewing {
            self.minor_peace.clear();
            self.minor_wars.clear();
        }
        for event in &report {
            if let c6_sim::Observation::WarDeclared { aggressor, target } = *event
                && self.sim.state().players().get(aggressor).unwrap().kind
                    == c6_sim::state::PlayerKind::CityState
            {
                self.minor_wars.push((aggressor, target));
            }
            if let c6_sim::Observation::PeaceMade { a, b } = *event
                && self.sim.state().players().get(a).unwrap().kind
                    == c6_sim::state::PlayerKind::CityState
            {
                self.minor_peace.insert((a, b));
            }
            if let c6_sim::Observation::CivicCompleted { player, civic } = *event
                && let Some(choice) = self.late_votes.remove(&player)
            {
                let report = self
                    .sim
                    .state()
                    .players()
                    .get(player)
                    .unwrap()
                    .research_reports
                    .iter()
                    .rposition(|signal| {
                        signal.completion
                            == c6_sim::state::reports::ResearchCompletion::Civic { player, civic }
                    })
                    .ok_or("missing discovery for civic vote")?;
                self.issue(
                    player,
                    Command::Progression(ProgressionOrder::QueueCivic {
                        selection: c6_sim::ResearchSelection::Single(choice),
                        mode: c6_sim::ResearchMode::CivicCompletion { report },
                    }),
                )?;
            }
        }
        Ok(())
    }
    // A replacement request clears the current operation even when it
    // cannot start. XP2 retains the new request if movement was spent
    // (Standard seed 42 swap 74096 and seed 46 ranged attack 22846).
    fn replace_unavailable(&mut self, actor: PlayerId, unit: UnitId, request: &Value) -> Check<()> {
        let u = self.sim.state().units().get(unit).unwrap();
        // Standard 44, 298982–299012. A swap costs the chariot a point,
        // but its new tile also removes the open-terrain bonus. It still
        // has the full movement allowance of its current position.
        let allowance = if request["type_key"] == "UNITOPERATION_MOVE_TO" {
            c6_sim::movement::individual_movement(self.sim.rules(), self.sim.state(), u)
        } else {
            u.movement_start
        };
        let spent = u.movement < allowance;
        if u.has_pending_operation() {
            self.issue(actor, Command::Movement(Move::Cancel { unit }))?;
        }
        if spent {
            self.waiting.insert(unit, Waiting::request(request));
        }
        Ok(())
    }
    fn civic(&self, key: &Value) -> Check<c6_core::CivicKind> {
        let key = key
            .as_str()
            .and_then(|v| v.strip_prefix("CIVIC_"))
            .ok_or("missing civic")?;
        let key = match key {
            "GAMES_RECREATION" => "games_and_recreation",
            "DRAMA_POETRY" => "drama_and_poetry",
            key => key,
        };
        self.sim
            .rules()
            .civics
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key))
            .map(|d| d.kind)
            .ok_or_else(|| format!("unknown civic {key}"))
    }
    fn civic_orders(&mut self, actor: PlayerId, queue: &[Value]) -> Check<()> {
        let choices = queue
            .iter()
            .map(|key| self.civic(key))
            .collect::<Check<Vec<_>>>()?;
        let player = self.sim.state().players().get(actor).unwrap();
        let pending = player.civic_queue().collect::<Vec<_>>();
        let Some(missing) = choices.strip_prefix(pending.as_slice()) else {
            return Err(format!(
                "unexpected civic queue {queue:?}, pending {pending:?}"
            ));
        };
        // CultureAi can vote again with a selection already pending,
        // including a duplicate. Validate each append against the
        // discovery that prompted it (Standard 79546, 108153).
        let mut reports = player
            .research_reports
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, signal)| {
                matches!(
                    signal.completion,
                    c6_sim::state::reports::ResearchCompletion::Civic { .. }
                )
                .then_some(index)
            })
            .take(
                missing
                    .len()
                    .saturating_sub(usize::from(pending.is_empty())),
            )
            .collect::<Vec<_>>();
        // The queue is sampled at the next save. A later seat can trigger
        // an inspiration after this AI has ended its turn (Standard 46,
        // 248531 and 248569). Require the completion before that save.
        if matches!(
            player.kind,
            c6_sim::state::PlayerKind::CityState | c6_sim::state::PlayerKind::FreeCities
        ) && !pending.is_empty()
            && reports.is_empty()
            && let [choice] = missing
        {
            self.late_votes.insert(actor, *choice);
            return Ok(());
        }
        for (index, &civic) in missing.iter().enumerate() {
            let order = if pending.is_empty() && index == 0 {
                ProgressionOrder::ChooseCivic { civic }
            } else {
                let report = reports.pop().ok_or("missing discovery for civic vote")?;
                ProgressionOrder::QueueCivic {
                    selection: c6_sim::ResearchSelection::Single(civic),
                    mode: c6_sim::ResearchMode::CivicCompletion { report },
                }
            };
            self.issue(actor, Command::Progression(order))?;
        }
        Ok(())
    }
    fn resolve_capture(&mut self, actor: PlayerId, a: &Value) -> Check<()> {
        let disposition = capture_disposition(&a["parameters"]["wire"])?;
        let (_, order) = self
            .last
            .as_ref()
            .filter(|(_, op)| {
                op["type_key"] == "UNITOPERATION_MOVE_TO" && op["owner"] == a["owner"]
            })
            .ok_or("missing capture move")?;
        let state = self.sim.state();
        let capture = state.pending_capture().ok_or("no pending capture")?;
        let city = capture.city;
        let target = plot(&order["parameters"]);
        let key = (actor, num(&a["city"]));
        if !state
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == actor && c.plot == target)
            || self.cities.contains_key(&key)
            || self
                .cities
                .iter()
                .any(|(&(owner, _), &id)| id == city && owner != capture.previous_owner)
        {
            return Err(format!("unexpected captured city {key:?} at {target:?}"));
        }
        self.issue(
            actor,
            Command::City(CityOrder::ResolveCapture { city, disposition }),
        )?;
        // The simulator retains its CityId. Windows allocates a new
        // owner-local ID before asking for the disposition.
        self.cities.retain(|_, id| *id != city);
        if disposition == c6_sim::CaptureDisposition::Keep {
            self.cities.insert(key, city);
        }
        Ok(())
    }
    fn founding_order(&self, a: &Value) -> Check<Command> {
        let r = self.sim.rules();
        let (prophet, _) = self
            .last
            .as_ref()
            .filter(|(_, op)| {
                op["type_key"] == "UNITOPERATION_FOUND_RELIGION" && op["owner"] == a["owner"]
            })
            .ok_or("missing prophet operation")?;
        let kind = c6_rules::ReligionKind::ALL
            .into_iter()
            .find(|k| a["choice"] == k.definition_index())
            .ok_or("unknown religion")?;
        let Some([follower, secondary]) = a["beliefs"].as_array().map(Vec::as_slice) else {
            return Err("expected two founding beliefs".into());
        };
        Ok(Command::Religion(c6_sim::ReligionOrder::FoundReligionAs {
            prophet: *prophet,
            kind,
            custom_name: None,
            follower_belief: belief_id(r, follower)?,
            founder_belief: belief_id(r, secondary)?,
        }))
    }

    fn step(&mut self, a: &Value) -> Check<()> {
        self.step_with_next(a, None)
    }

    fn step_with_next(&mut self, a: &Value, next: Option<&Value>) -> Check<()> {
        // A retry must immediately follow the lethal attack's result.
        let fallen = self.fallen_attack.take();
        match a["kind"].as_str().unwrap() {
            "frame" => {
                if !self.late_votes.is_empty() {
                    return Err("missing discovery for civic vote".into());
                }
                if self.ended {
                    self.sim.finish_orders();
                }
                return self.check(a);
            }
            "result" => {
                let (id, order) = self.last.take().ok_or("orphan result")?;
                if order["event_index"] != a["action"] {
                    return Err("mismatched unit result".into());
                }
                self.check_unit(id, &a["after"]).map_err(|e| {
                    format!(
                        "after {} at event {} (player {}, unit {}, {}): {e}",
                        order["type_key"],
                        order["event_index"],
                        order["owner"],
                        order["unit"],
                        order["unit_key"]
                    )
                })?;
                // Standard 43, 142691 and 150275. The barbarian AI can
                // repeat an attack after the warrior died. Windows still
                // has a detached unit object until cleanup. It queues the
                // retry without starting it or spending another attack.
                if order["type_key"] == "UNITOPERATION_MOVE_TO"
                    && order["flags"] == 16
                    && order["handler"] == 19
                    && self.sim.state().units().get(id).is_none()
                {
                    let retry = order["before"]["x"] == -9999;
                    let mut expected = order["before"].clone();
                    expected["x"] = (-9999).into();
                    expected["y"] = (-9999).into();
                    expected["damage"] = 100.into();
                    expected["moves"] = 0.into();
                    expected["attacks"] = 0.into();
                    expected["activity"] = "6b25012e".into();
                    expected["queue"] = i32::from(retry).into();
                    expected["front"] = if retry {
                        order["handler"].clone()
                    } else {
                        (-1).into()
                    };
                    if retry && expected != a["after"] {
                        return Err(format!(
                            "incorrect queued attack on removed {id:?}: expected {expected}"
                        ));
                    }
                    if !retry && expected == a["after"] {
                        let mut repeat = order;
                        repeat["before"] = expected;
                        self.fallen_attack = Some((id, repeat));
                    }
                }
                self.results += 1;
                return Ok(());
            }
            "action" => {}
            _ => return Err(format!("unexpected record {a}")),
        }

        let raw = num(&a["owner"]);
        let actor = seat(raw);
        let name = a["name"].as_str().unwrap();
        let active = self.sim.state().active_player();
        if name == "activate" {
            if raw == 63 {
                self.new_musters = raids::new_musters(&self.previous_camps, &a["camps"]);
            }
            self.boosts_before_activation =
                self.sim.state().players().get(actor).unwrap().civic_boosts;
            if actor != active {
                if !self.ended {
                    return Err("missing end of turn".into());
                }
                let pending = self.sim.obligations(active);
                let end = if !pending.is_empty()
                    && pending.iter().all(|ob| {
                        matches!(
                            ob,
                            c6_sim::Obligation::ChooseProduction(_)
                                | c6_sim::Obligation::ChooseCivic
                                | c6_sim::Obligation::ChooseTech
                        )
                    }) {
                    Command::ForceEndTurn
                } else {
                    Command::EndTurn
                };
                self.issue(active, end)?;
            }
            // The simulator completes an empty Free Cities turn internally.
            if raw == 62
                && self.sim.state().active_player() == seat(63)
                && self.sim.state().turn() == num(&a["turn"])
            {
                let p = self.sim.state().players().get(actor).unwrap();
                if p.cities.is_empty() && p.units.is_empty() {
                    self.ended = false;
                    return Ok(());
                }
            }
            self.ended = false;
            if actor != self.sim.state().active_player()
                || num(&a["turn"]) != self.sim.state().turn()
            {
                return Err(format!(
                    "expected {actor:?} got {:?}",
                    self.sim.state().active_player()
                ));
            }
            self.waiting
                .retain(|&id, request| request.retain_on_activation(self.sim.state(), actor, id));
            return Ok(());
        }
        // Research can pause activation before units refresh. Counting
        // recruits then would treat units that moved last turn as busy (Online 36622).
        if raw == 63 && active == actor && name != "research" {
            if name == "deactivate" && !a["camps"].is_array() {
                return Err("missing camp orders, prepare this recording with game.py".into());
            }
            self.barbarian_orders()?;
            if name == "deactivate" {
                self.previous_camps = a["camps"].clone();
            }
        }
        if name == "deactivate" {
            if (active != actor && !(raw == 62 && active == seat(63))) || self.ended {
                return Err("wrong player ending turn".into());
            }
            // The inlined AI choice can be absent from the call log.
            // Recover the outstanding order before ending the seat. Never
            // infer the choice from a civic that completed next turn.
            // A lone selection can also change between turns (Standard
            // 47473). As before, leave that switch to the explicit civic
            // order. Only additional votes need the pending prefix.
            if let Some(queue) = a["civic_queue"].as_array()
                && !queue.is_empty()
                && (queue.len() > 1
                    || self
                        .sim
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .current_civic
                        .is_none())
            {
                self.civic_orders(actor, queue)?;
            }
            // The AI disperses crowded formations before deactivation,
            // outside the recorded unit operation calls.
            if active == actor
                && c6_sim::movement::orders::needs_dispersion(self.sim.world(), actor)
            {
                self.issue(actor, Command::Movement(Move::DisperseStacks))?;
            }
            self.ended = true;
            return Ok(());
        }
        let pantheon = self.pantheon.take();
        let key = a["type_key"].as_str().unwrap_or(name);
        if matches!(
            key,
            "APPOINT_GOVERNOR"
                | "ASSIGN_GOVERNOR"
                | "PROMOTE_GOVERNOR"
                | "appoint_governor"
                | "assign_governor"
                | "promote_governor"
        ) {
            return self.governor_order(actor, key, a);
        }
        let p = &a["parameters"];
        if key == "CITYCOMMAND_DESTROY" {
            return self.resolve_capture(actor, a);
        }
        let city = if a["city"].is_number() {
            Some(self.city(actor, num(&a["city"]), None)?)
        } else {
            None
        };
        let r = self.sim.rules();
        let cmd = match key {
            "deal" => return self.deal(actor, a),
            "make_peace" => {
                let target = seat(num(&a["choice"]));
                if a["flag"] != 0 {
                    return Err(format!("unknown peace flag {}", a["flag"]));
                }
                // City-states follow a patron's peace (Standard 42, 360001)
                // or leave a war when patronage changes (374190). Check each
                // call against a peace event from the preceding command.
                let state = self.sim.state();
                let players = state.players();
                if players.get(actor).ok_or("missing peace actor")?.kind
                    == c6_sim::state::PlayerKind::CityState
                {
                    if !state.is_at_war(actor, target) && self.minor_peace.remove(&(actor, target))
                    {
                        return Ok(());
                    }
                    return Err(format!("missing automatic peace {actor:?} with {target:?}"));
                }
                // Major powers settle through negotiated deals. MakePeace
                // would only send an offer in that case.
                if players.get(target).ok_or("missing peace target")?.kind
                    != c6_sim::state::PlayerKind::CityState
                {
                    return Err(format!("expected negotiated peace with {target:?}"));
                }
                Command::Diplomacy(c6_sim::DiplomacyOrder::MakePeace { target })
            }
            "denounce" if a["flag"] == 1 => Command::Diplomacy(c6_sim::DiplomacyOrder::Denounce {
                target: seat(num(&a["choice"])),
            }),
            "declare_war" => {
                use c6_sim::state::diplomacy::WarCause;
                // Types.Hash in the pinned XP2 gameplay database.
                const SURPRISE_WAR: i64 = 0x4396_d725;
                const SUZERAIN_WAR: i64 = 0x5064_ce64;
                let target = seat(num(&a["choice"]));
                match a["arg"].as_i64() {
                    Some(SURPRISE_WAR) => {
                        Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWarWithCause {
                            target,
                            cause: WarCause::Surprise,
                        })
                    }
                    Some(SUZERAIN_WAR) => {
                        // First contact can trigger nested declarations. Windows
                        // records calls on entry, while simulator events appear
                        // after contact. The final declaration can also reverse
                        // the initiator (Standard 42, 377990 through 378007).
                        let state = self.sim.state();
                        let d = state.diplomacy();
                        let initiator = if d.get(actor, target).initiated_war.is_some() {
                            actor
                        } else {
                            target
                        };
                        let cause = d.war_cause(actor, target);
                        if matches!(cause, Some(WarCause::Suzerain(patron))
                            if state.suzerain(initiator) == Some(patron))
                            && state.is_at_war(actor, target)
                            && state
                                .suzerain(actor)
                                .is_some_and(|patron| state.is_at_war(patron, target))
                            && let Some(i) = self
                                .minor_wars
                                .iter()
                                .position(|&pair| pair == (actor, target))
                        {
                            self.minor_wars.swap_remove(i);
                            return Ok(());
                        }
                        return Err(format!(
                            "missing suzerain war {actor:?} against {target:?}, found {cause:?}"
                        ));
                    }
                    arg => return Err(format!("unknown declaration of war {arg:?}")),
                }
            }
            "recruit_person" => {
                // AI point claims resolve inside the simulator when points
                // accrue. Check the recorded choice without a second grant.
                let person = individual(&a["key"])?;
                let state = self.sim.state();
                let (owner, unit) = state
                    .great_people()
                    .past
                    .iter()
                    .find(|p| p.person == person && p.turn == state.turn() && a["turn"] == p.turn)
                    .and_then(|p| p.recipient)
                    .ok_or_else(|| format!("missing recruitment of {} by {actor:?}", a["key"]))?;
                if owner != actor || !self.confirmed_recruits.insert(unit) {
                    return Err(format!(
                        "unexpected recruitment of {} by {actor:?}",
                        a["key"]
                    ));
                }
                return Ok(());
            }
            "PATRONIZE_GREAT_PERSON" => patronage(a)?,
            // The pinned XP2 Governments and CommemorationTypes tables
            // use the same order as the stock rules.
            "government" => {
                let government = r
                    .governments
                    .get(num(&a["choice"]) as usize)
                    .ok_or("unknown government")?
                    .kind;
                Command::Progression(ProgressionOrder::SetGovernment { government })
            }
            "COMMEMORATE" => {
                let dedication = *c6_rules::Dedication::ALL
                    .get(num(&a["fields"]["6a475e64"]) as usize)
                    .ok_or("unknown dedication")?;
                Command::Progression(ProgressionOrder::ChooseDedication { dedication })
            }
            "envoy" => Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy {
                city_state: seat(num(&a["choice"])),
            }),
            "LEVY_MILITARY" => Command::Diplomacy(c6_sim::DiplomacyOrder::Levy {
                city_state: seat(num(&a["fields"]["0483191c"])),
            }),
            "delegation" | "embassy" if a["flag"] == 1 => {
                use c6_sim::DiplomacyOrder;
                use c6_sim::state::diplomacy::DiplomaticMission;
                let target = seat(num(&a["choice"]));
                let mission = if name == "delegation" {
                    DiplomaticMission::Delegation
                } else {
                    DiplomaticMission::Embassy
                };
                self.issue(
                    actor,
                    Command::Diplomacy(DiplomacyOrder::OfferMission { target, mission }),
                )?;
                return self.issue(
                    target,
                    Command::Diplomacy(DiplomacyOrder::AnswerMission {
                        sender: actor,
                        accept: true,
                    }),
                );
            }
            "BRIBE_CLAN" => {
                let camp = PlotId::new(num(&a["fields"]["0d893a64"]));
                let cmd = Command::Combat(c6_sim::CombatOrder::ClanDeal {
                    camp,
                    deal: c6_rules::barbarians::ClanDeal::Bribe,
                });
                // XP2 tries every turn even when the optional Clans mode
                // is disabled. Check that this request remains unavailable.
                if self.sim.state().clan_claim_counter().is_none() {
                    return match self.sim.validate(actor, &cmd) {
                        Err(c6_sim::CommandError::Rule(reason))
                            if reason == "unavailable clan deal" =>
                        {
                            Ok(())
                        }
                        result => Err(format!("unexpected clan deal {result:?}")),
                    };
                }
                cmd
            }
            "cancel_move" | "cancel_fortify" | "cancel_swap" | "cancel_build_improvement" => {
                let unit = *self
                    .units
                    .get(&(actor, num(&a["unit"])))
                    .ok_or_else(|| format!("unknown unit in {a}"))?;
                // Standard 46, 235681. The horse archer cancels a queued
                // swap before requesting a move to its own tile.
                if matches!(
                    (key, self.waiting.get(&unit)),
                    ("cancel_move", Some(Waiting::Other(19)))
                        | ("cancel_swap", Some(Waiting::Swap(_)))
                        // Standard 43, 233682. A spent Legion cancels its
                        // queued Roman Fort before the next activation.
                        | ("cancel_build_improvement", Some(Waiting::Other(2)))
                ) {
                    self.waiting.remove(&unit);
                    return Ok(());
                }
                let u = self
                    .sim
                    .state()
                    .units()
                    .get(unit)
                    .ok_or("cleared missing unit")?;
                use c6_sim::state::StandingOrder::*;
                if !matches!(
                    (key, u.standing_order),
                    (
                        "cancel_move",
                        MoveTo { .. } | HeldMoveTo { .. } | QueuedMoveTo { .. }
                    ) | ("cancel_fortify", HeldFortify | QueuedFortify | Fortify)
                ) {
                    return Err(format!("{key} for {unit:?} with {:?}", u.standing_order));
                }
                Command::Movement(Move::Cancel { unit })
            }
            "found_pantheon" => {
                let belief = belief_id(r, &a["key"])?;
                self.pantheon = Some(actor);
                Command::Religion(c6_sim::ReligionOrder::FoundPantheon { belief })
            }
            "found_religion" => self.founding_order(a)?,
            "production_clear" => {
                let city = city.ok_or("missing city")?;
                let size = self.sim.state().cities().get(city).unwrap().queue.len();
                for index in (0..size).rev() {
                    self.issue(
                        actor,
                        Command::City(CityOrder::CancelProduction { city, index }),
                    )?;
                }
                return Ok(());
            }
            "civic" => {
                let civic = self.civic(&a["key"])?;
                // XP2 reports progress on Mysticism immediately after founding
                // a pantheon. Check the inspiration without changing research.
                if pantheon == Some(actor) && civic == c6_core::CivicKind::Mysticism {
                    if !self
                        .sim
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .civic_boosts
                        .contains(civic.index())
                    {
                        return Err("missing inspiration for Mysticism".into());
                    }
                    return Ok(());
                }
                // CivicProgressChanged covers both ongoing research and
                // inspirations earned while a district finishes. China
                // received State Workforce while studying Craftsmanship.
                let player = self.sim.state().players().get(actor).unwrap();
                if a["hash"] == "c5613042"
                    && !self.boosts_before_activation.contains(civic.index())
                    && player.civic_boosts.contains(civic.index())
                {
                    return Ok(());
                }
                if player.current_civic == Some(civic) {
                    return Ok(());
                }
                Command::Progression(ProgressionOrder::ChooseCivic { civic })
            }
            "research" => {
                let tech = a["key"].as_str().unwrap()[5..].to_ascii_lowercase();
                let tech = match tech.as_str() {
                    "the_wheel" => "wheel",
                    other => other,
                };
                let tech = r
                    .techs
                    .iter()
                    .find(|t| t.key == tech)
                    .ok_or(format!("unknown {tech}"))?
                    .kind;
                Command::Progression(ProgressionOrder::ChooseTech { tech })
            }
            "CITYCOMMAND_PURCHASE" if p["purchase_mode"] == 4 && p["item_index"] == -1 => {
                let city = city.ok_or("missing city")?;
                Command::City(CityOrder::PurchasePlot {
                    city,
                    plot: plot(p),
                })
            }
            "CITYCOMMAND_RANGE_ATTACK" => {
                let city = city.ok_or("missing city")?;
                let goal = plot(p);
                let Some(c6_sim::combat::CombatTarget::Unit(target)) =
                    c6_sim::combat::field_target(self.sim.world(), actor, goal)
                else {
                    return Err(format!("no city strike defender at {goal:?}"));
                };
                // The request names the city and target plot, even when
                // the shot comes from its Encampment (Standard 346396).
                use c6_sim::CombatOrder;
                let center = Command::Combat(CombatOrder::Strike(
                    c6_sim::combat::strikes::Site::City(city),
                    target,
                ));
                if self.sim.validate(actor, &center).is_err() {
                    let c = self.sim.state().cities().get(city).ok_or("missing city")?;
                    for &district in &c.districts {
                        let shot = Command::Combat(CombatOrder::Strike(
                            c6_sim::combat::strikes::Site::District(district),
                            target,
                        ));
                        if self.sim.validate(actor, &shot).is_ok() {
                            return self.issue(actor, shot);
                        }
                    }
                }
                center
            }
            "CITYCOMMAND_SET_FOCUS" => {
                let city = city.ok_or("missing city")?;
                let focus = match p["wire"].as_str() {
                    Some("0100000000000000000000000000000001") => c6_sim::state::CitizenFocus::Food,
                    Some("0100000000000000000000000000000000") => {
                        c6_sim::state::CitizenFocus::Balanced
                    }
                    _ => return Err(format!("unknown citizen focus {p}")),
                };
                Command::City(CityOrder::SetCitizenFocus { city, focus })
            }
            "CITYOPERATION_BUILD" | "CITYCOMMAND_PURCHASE" => {
                let city = city.ok_or("missing city")?;
                let item = p["item"].as_str().ok_or("missing item")?;
                let item = if let Some(k) = item.strip_prefix("UNIT_") {
                    ProductionItem::Unit(
                        r.units
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(k))
                            .ok_or(item)?
                            .kind,
                    )
                } else if let Some(k) = item.strip_prefix("BUILDING_") {
                    if let Some(kind) = building_kind(r, k) {
                        // A pillaged building keeps its host and is repaired
                        // with an ordinary build order (Standard 268953, 278946).
                        let c = self.sim.state().cities().get(city).ok_or("unknown city")?;
                        if key == "CITYOPERATION_BUILD"
                            && c.pillaged_buildings.contains(kind.index())
                        {
                            ProductionItem::RepairBuilding(kind)
                        } else {
                            ProductionItem::Building(kind)
                        }
                    } else {
                        let kind = r
                            .wonders
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(k))
                            .ok_or(item)?
                            .kind;
                        ProductionItem::Wonder {
                            kind,
                            plot: plot(p),
                        }
                    }
                } else if let Some(k) = item.strip_prefix("DISTRICT_") {
                    let k = match k {
                        "THEATER" => "theater_square",
                        _ => k,
                    };
                    let kind = r
                        .districts
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(k))
                        .ok_or(item)?
                        .kind;
                    // Windows sends the same build request for a repair
                    // and a new district. Only the matching pillaged site
                    // in this city can be repaired (Standard 162192).
                    let plot = plot(p);
                    let state = self.sim.state();
                    let repair = state
                        .board()
                        .district(plot)
                        .and_then(|id| state.districts().get(id))
                        .filter(|d| {
                            key == "CITYOPERATION_BUILD"
                                && d.city == city
                                && d.kind == kind
                                && d.pillaged
                        });
                    match repair {
                        Some(d) => ProductionItem::RepairDistrict(d.id),
                        None => ProductionItem::District { kind, plot },
                    }
                } else if let Some(k) = item.strip_prefix("PROJECT_") {
                    let k = match k {
                        "ENHANCE_DISTRICT_HOLY_SITE" => "holy_site_prayers",
                        "ENHANCE_DISTRICT_CAMPUS" => "campus_research_grants",
                        "ENHANCE_DISTRICT_ENCAMPMENT" => "encampment_training",
                        "ENHANCE_DISTRICT_HARBOR" => "harbor_shipping",
                        "ENHANCE_DISTRICT_INDUSTRIAL_ZONE" => "industrial_zone_logistics",
                        "ENHANCE_DISTRICT_COMMERCIAL_HUB" => "commercial_hub_investment",
                        "ENHANCE_DISTRICT_THEATER" => "theater_square_festival",
                        "LAUNCH_EARTH_SATELLITE" => "earth_satellite",
                        "LAUNCH_MOON_LANDING" => "moon_landing",
                        "LAUNCH_MARS_BASE" => "mars_colony",
                        "LAUNCH_EXOPLANET_EXPEDITION" => "exoplanet",
                        other => other,
                    };
                    ProductionItem::Project(
                        r.projects
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(k))
                            .ok_or(item)?
                            .kind,
                    )
                } else {
                    return Err(format!("unsupported {item}"));
                };
                if key == "CITYOPERATION_BUILD" {
                    // Windows can request Ancient Walls even before Free Cities
                    // know Masonry (Standard 43, 219237 and 597755). Require a
                    // simulator rejection and immediate replacement for this city.
                    if item == ProductionItem::Building(BuildingKind::AncientWalls)
                        && self.sim.state().players().get(actor).unwrap().kind
                            == c6_sim::state::PlayerKind::FreeCities
                        && next.is_some_and(|n| {
                            n["type_key"] == key
                                && n["step"] == a["step"]
                                && n["owner"] == a["owner"]
                                && n["city"] == a["city"]
                                && n["parameters"]["item"] != p["item"]
                        })
                        && matches!(self.sim.validate(actor, &Command::City(CityOrder::Produce {append:false, city, item })), Err(c6_sim::CommandError::Rule(reason)) if reason == "missing prerequisite technology")
                    {
                        return Ok(());
                    }
                    match item {
                        // A wonder build proposes a site even when resuming
                        // invested work. Validate the proposal and keep the
                        // original construction account (Standard 232425).
                        ProductionItem::Wonder { kind, plot } => {
                            Command::City(CityOrder::Construct {
                                city,
                                request: c6_sim::state::ConstructionRequest::Wonder {
                                    kind,
                                    plot: Some(plot),
                                },
                                append: false,
                            })
                        }
                        _ => Command::City(CityOrder::Produce {
                            append: false,
                            city,
                            item,
                        }),
                    }
                } else {
                    if p["formation"].as_i64().unwrap_or(0) != 0 {
                        return Err(format!("unhandled formation {p}"));
                    }
                    Command::City(match (p["yield_index"].as_i64(), item) {
                        (Some(2), item) => CityOrder::Purchase {
                            currency: c6_sim::economy::Currency::Gold,
                            city,
                            item,
                        },
                        (Some(5), ProductionItem::Unit(unit)) => CityOrder::Purchase {
                            currency: c6_sim::economy::Currency::Faith,
                            city,
                            item: c6_sim::state::ProductionItem::Unit(unit),
                        },
                        (Some(5), ProductionItem::Building(building)) => CityOrder::Purchase {
                            currency: c6_sim::economy::Currency::Faith,
                            city,
                            item: c6_sim::state::ProductionItem::Building(building),
                        },
                        _ => return Err(format!("unknown purchase {p}")),
                    })
                }
            }
            _ if !a["before"].is_null() => {
                let b = &a["before"];
                if name == "unit_operation" && b["x"] == -9999 {
                    let (id, prior) =
                        fallen.ok_or("operation on removed unit without lethal attack")?;
                    if self.last.is_some()
                        || self.sim.state().units().get(id).is_some()
                        || self.units.get(&(actor, num(&a["unit"]))) != Some(&id)
                        || [
                            "owner",
                            "unit",
                            "turn",
                            "step",
                            "name",
                            "type_key",
                            "unit_key",
                            "handler",
                            "flags",
                            "parameters",
                            "mode",
                            "append",
                            "before",
                        ]
                        .iter()
                        .any(|&field| a[field] != prior[field])
                    {
                        return Err(format!("invalid repeated attack on removed {id:?}"));
                    }
                    self.waiting.insert(id, Waiting::request(a));
                    self.last = Some((id, a.clone()));
                    return Ok(());
                }
                let unit = self.unit(b, a["unit_key"].as_str().unwrap())?;
                // The AI drops its route before calling Promote. A started
                // move keeps mission activity (Online 61932), but an order
                // queued while out of moves never started (Standard 204261).
                if key == "UNITCOMMAND_PROMOTE" {
                    use c6_sim::state::StandingOrder::{MoveTo, QueuedMoveTo};
                    // A move to the current tile after spending movement
                    // waits outside the simulator's standing orders. It
                    // never enters mission activity (Standard 46, 182711
                    // and 186323).
                    if self.waiting.get(&unit) == Some(&Waiting::Other(19)) {
                        self.waiting.remove(&unit);
                    }
                    let order = self.sim.state().units().get(unit).unwrap().standing_order;
                    if matches!(order, MoveTo { .. } | QueuedMoveTo { .. }) {
                        self.issue(actor, Command::Movement(Move::Cancel { unit }))?;
                        if matches!(order, MoveTo { .. }) {
                            self.mission_without_order.insert(unit);
                        }
                    }
                }
                self.check_unit(unit, b)
                    .map_err(|e| format!("before {key}: {e}"))?;
                if self.last.is_some() {
                    return Err("unresolved action".into());
                }
                self.last = Some((unit, a.clone()));
                if name == "unit_operation" {
                    self.mission_without_order.remove(&unit);
                }
                // These commands spend the remaining moves without replacing
                // the queue. Plunder can run during a movement request
                // (Online 52528), and Condemn preserves the archer's activity
                // (Standard 45, 279220).
                match key {
                    "UNITCOMMAND_PLUNDER_TRADE_ROUTE" => {
                        return self.issue(
                            actor,
                            Command::Combat(c6_sim::CombatOrder::Occupy(
                                unit,
                                c6_sim::combat::occupation::Action::Plunder,
                            )),
                        );
                    }
                    "UNITCOMMAND_CONDEMN_HERETIC" => {
                        return self.issue(
                            actor,
                            Command::Combat(c6_sim::CombatOrder::Occupy(
                                unit,
                                c6_sim::combat::occupation::Action::Condemn,
                            )),
                        );
                    }
                    _ => {}
                }
                if name == "finish_moves" {
                    return self.issue(actor, Command::Movement(Move::FinishMoves { unit }));
                }
                // Leaving a formation preserves the unit's deferred order.
                // Standard seed 45, 63912 survives 66833 until EnterFormation.
                if key == "UNITCOMMAND_EXIT_FORMATION" {
                    return self.issue(actor, Command::Movement(Move::BreakEscort { unit }));
                }
                let previous = self.waiting.remove(&unit);
                if key == "UNITOPERATION_MAKE_TRADE_ROUTE"
                    && (b["moves"] == 0 || previous == Some(Waiting::Other(18)))
                {
                    // A newly placed trader can receive its destination
                    // before it can move. Replacing a queued dispatch
                    // consumes the turn (Online 49900 and 53926).
                    self.waiting.insert(unit, Waiting::Other(18));
                    if b["moves"] != 0 {
                        self.issue(actor, Command::Movement(Move::FinishMoves { unit }))?;
                    }
                    return Ok(());
                }
                if key == "UNITOPERATION_MOVE_TO" && plot(b) == plot(p) {
                    // A move to the current tile replaces the old route.
                    // With full movement it clears immediately (Standard
                    // 82782). After moving, only the new request remains
                    // queued and the unit wakes (Standard seed 44, 176182).
                    return self.replace_unavailable(actor, unit, a);
                }
                if matches!(
                    key,
                    "UNITOPERATION_FOUND_CITY"
                        | "UNITOPERATION_PILLAGE"
                        | "UNITOPERATION_BUILD_IMPROVEMENT"
                        | "UNITOPERATION_REMOVE_IMPROVEMENT"
                        | "UNITOPERATION_REPAIR"
                        | "UNITOPERATION_REMOVE_FEATURE"
                        | "UNITOPERATION_HARVEST_RESOURCE"
                        | "UNITOPERATION_REMOVE_HERESY"
                        | "UNITOPERATION_SPREAD_RELIGION"
                ) && b["moves"] == 0
                {
                    // Replacing a move clears it before the new operation
                    // waits for movement (Standard 83266).
                    if self
                        .sim
                        .state()
                        .units()
                        .get(unit)
                        .unwrap()
                        .has_pending_operation()
                    {
                        self.issue(actor, Command::Movement(Move::Cancel { unit }))?;
                    }
                    // An unstarted order may be replaced on the same turn
                    // (Standard 29000 followed by Skip at 29003).
                    self.waiting.insert(unit, Waiting::request(a));
                    return Ok(());
                }
                match key {
                    "UNITOPERATION_REMOVE_HERESY" => {
                        // A missionary can request a purge after moving (Standard 45,
                        // 214723). It cannot perform one. The request waits until
                        // Spread Religion replaces it on the next activation.
                        let u = self.sim.state().units().get(unit).unwrap();
                        if !self.sim.rules().unit(u.kind).flags.requires_inquisition {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        Command::Religion(c6_sim::ReligionOrder::RemoveHeresy { inquisitor: unit })
                    }
                    "UNITOPERATION_EVANGELIZE_BELIEF" => {
                        use c6_sim::ReligionOrder;
                        if a["belief"].is_null() {
                            // A rejected request has no nested belief selection.
                            let cmd =
                                Command::Religion(ReligionOrder::Evangelize { apostle: unit });
                            if let Err(c6_sim::CommandError::Rule(reason)) =
                                self.sim.validate(actor, &cmd)
                                && reason == "all beliefs already earned"
                            {
                                return self.replace_unavailable(actor, unit, a);
                            }
                            return Err("missing evangelization belief".into());
                        }
                        Command::Religion(ReligionOrder::EvangelizeBelief {
                            apostle: unit,
                            belief: belief_id(self.sim.rules(), &a["belief"])?,
                        })
                    }
                    "UNITOPERATION_SPREAD_RELIGION" => {
                        let cmd = Command::Religion(c6_sim::ReligionOrder::SpreadReligion { unit });
                        // A blocked approach can leave the missionary outside
                        // every city's spread radius (Standard 45, 252568).
                        if let Err(c6_sim::CommandError::Rule(reason)) =
                            self.sim.validate(actor, &cmd)
                            && reason == "no eligible city in range"
                        {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        cmd
                    }
                    "UNITOPERATION_MAKE_TRADE_ROUTE" => {
                        let origin = coordinates(&p["origin_x"], &p["origin_y"]);
                        if origin != plot(b) || p["route"] != -1 {
                            return Err(format!("unsupported trade request {p}"));
                        }
                        let goal = coordinates(&p["destination_x"], &p["destination_y"]);
                        let (destination, _) = self
                            .sim
                            .state()
                            .cities()
                            .iter()
                            .find(|(_, c)| c.plot == goal)
                            .ok_or_else(|| format!("no city at {goal:?}"))?;
                        Command::Unit(UnitOrder::EstablishTradeRoute {
                            trader: unit,
                            destination,
                        })
                    }
                    "UNITOPERATION_PILLAGE" => {
                        let cmd = Command::Combat(c6_sim::CombatOrder::Pillage { unit });
                        // A spent horseman can queue Pillage (Standard 36668).
                        // A fresh galley whose approach failed can also try
                        // an empty tile (Standard seed 46, 93784). The result
                        // must then match the unchanged movement and empty queue.
                        if let Err(c6_sim::CommandError::Rule(reason)) =
                            self.sim.validate(actor, &cmd)
                            && matches!(
                                reason.as_str(),
                                "insufficient movement to pillage" | "nothing pillageable on plot"
                            )
                        {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        cmd
                    }
                    "UNITOPERATION_RANGE_ATTACK" => {
                        let attack = Command::Combat(c6_sim::CombatOrder::RangeAttack {
                            attacker: unit,
                            plot: plot(p),
                        });
                        // Shared sight can reveal a target the archer
                        // cannot fire on. After moving, a blocked shot
                        // replaces the current operation and stays queued
                        // (Standard 46, 110182 and Standard 43, 99217).
                        // The prior archer may already have killed the
                        // target. XP2 rejects the second request without
                        // spending an attack (Standard 44, 195892/195921).
                        if let Err(c6_sim::CommandError::Combat(reason)) =
                            self.sim.validate(actor, &attack)
                            && matches!(
                                reason.as_str(),
                                "NotVisible" | "OutOfRange" | "CannotAttack" | "NoValidTarget"
                            )
                        {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        attack
                    }
                    "UNITCOMMAND_ACTIVATE_GREAT_PERSON" => {
                        Command::Unit(UnitOrder::ActivateGreatPerson { unit })
                    }
                    "UNITCOMMAND_WONDER_PRODUCTION" => {
                        Command::Unit(UnitOrder::WonderProduction { unit })
                    }
                    "UNITCOMMAND_DELETE" => Command::Unit(UnitOrder::Delete { unit }),
                    "UNITCOMMAND_UPGRADE" => Command::Unit(UnitOrder::UpgradeUnit { unit }),
                    "UNITCOMMAND_ENTER_FORMATION" => {
                        if p["target_owner"] != raw || p["component"] != 1 {
                            return Err(format!("invalid escort target {p}"));
                        }
                        let id = num(&p["target_id"]);
                        // Captured builders get a new owner-local ID before
                        // appearing in a save. Require a unique legal partner.
                        let charge = if let Some(&other) = self.units.get(&(actor, id)) {
                            other
                        } else {
                            let mut candidates =
                                self.sim.runtime().units_at(plot(b)).filter(|other| {
                                    !self.units.values().any(|known| known == other)
                                        && self
                                            .sim
                                            .validate(
                                                actor,
                                                &Command::Movement(Move::Escort {
                                                    guard: unit,
                                                    charge: *other,
                                                }),
                                            )
                                            .is_ok()
                                });
                            let other = candidates.next().ok_or("missing escort partner")?;
                            if candidates.next().is_some() {
                                return Err("ambiguous escort partner".into());
                            }
                            self.units.insert((actor, id), other);
                            other
                        };
                        // EnterFormation clears operations for both participants.
                        // The target may still be waiting outside the engine
                        // (Standard 98122, a settler queued to found a city).
                        self.waiting.remove(&charge);
                        Command::Movement(Move::Escort {
                            guard: unit,
                            charge,
                        })
                    }
                    "UNITCOMMAND_PROMOTE" => {
                        let key = p["item"]
                            .as_str()
                            .and_then(|k| k.strip_prefix("PROMOTION_"))
                            .ok_or_else(|| format!("unknown promotion {p}"))?;
                        let promotion = self
                            .sim
                            .rules()
                            .promotions
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key))
                            .ok_or_else(|| format!("unknown promotion {key}"))?
                            .kind;
                        Command::Unit(UnitOrder::PromoteUnit { unit, promotion })
                    }
                    // The nested found_religion action supplies the identity
                    // and beliefs. Retain this operation for the result check.
                    "UNITOPERATION_FOUND_RELIGION" => return Ok(()),
                    "UNITOPERATION_FOUND_CITY" => {
                        let order = Command::Unit(UnitOrder::FoundCity {
                            settler: unit,
                            name: String::new(),
                        });
                        // A request may be rejected by the minimum distance
                        // rule (Online 54216). The next result must match
                        // the unchanged settler including its movement.
                        if matches!(self.sim.validate(actor,&order),Err(c6_sim::CommandError::Rule(reason)) if reason=="too close to an existing city")
                        {
                            return Ok(());
                        }
                        order
                    }
                    "UNITOPERATION_MOVE_TO" => {
                        let destination = plot(p);
                        let flags = num(&p["flags"]);
                        let state = self.sim.state();
                        let u = state.units().get(unit).unwrap();
                        let visible = state
                            .players()
                            .get(actor)
                            .unwrap()
                            .visible
                            .contains(destination.index());
                        if std::env::var("C6_INSPECT_ACTION")
                            .is_ok_and(|v| v == a["event_index"].to_string())
                        {
                            let board = state.board();
                            let viewer = state.players().get(actor).unwrap();
                            let radius = board.geometry().distance(u.plot, destination).max(4);
                            let mut paths = c6_sim::movement::SpatialQueries::new(
                                self.sim.rules(),
                                state,
                                self.sim.runtime(),
                                actor,
                            );
                            let now = paths.danger().to_vec();
                            let future = paths.take_next_turn_danger();
                            let influence = paths.take_observed_influence();
                            for (pos, _) in board.geometry().in_radius(u.plot, radius + 1) {
                                if board.geometry().distance(pos, destination) > radius + 1 {
                                    continue;
                                }
                                let units = self
                                    .sim
                                    .runtime()
                                    .units_at(pos)
                                    .filter_map(|id| state.units().get(id))
                                    .map(|v| (v.id, v.owner, &self.sim.rules().unit(v.kind).key))
                                    .collect::<Vec<_>>();
                                let i = pos.index();
                                eprintln!(
                                    "tile {i} {:?} {:?} hills={} owner={:?} seen={} visible={} danger {} {} {} units={units:?}",
                                    board.terrain(pos),
                                    board.feature(pos),
                                    board.is_hills(pos),
                                    board.owner(pos),
                                    viewer.discovered.contains(i),
                                    viewer.visible.contains(i),
                                    now[i],
                                    future[i],
                                    influence[i]
                                );
                            }
                        }
                        let mut q = c6_sim::movement::SpatialQueries::new(
                            self.sim.rules(),
                            state,
                            self.sim.runtime(),
                            actor,
                        );
                        if std::env::var_os("C6_ROUTES").is_some() {
                            let describe = |path: Option<&[c6_sim::movement::Arrival]>| {
                                path.map(|r| {
                                    r.iter()
                                        .map(|a| (a.plot.index(), a.turn))
                                        .collect::<Vec<_>>()
                                })
                            };
                            eprintln!(
                                "event {} unit {unit:?} from {:?} to {destination:?} visible={visible} flags={flags:x}, known {:?}, projected {:?}, attack {:?}, ordered {:?}",
                                a["event_index"],
                                u.plot,
                                describe(q.ordered(unit, destination, Policy::KNOWN)),
                                describe(q.ordered(unit, destination, Policy::PROJECTED)),
                                describe(q.ordered(unit, destination, Policy::PREVIEW)),
                                describe(q.ordered(unit, destination, Policy::MOVE))
                            );
                        }
                        if flags & 0x10 != 0 {
                            return self.issue(
                                actor,
                                Command::Movement(Move::AttackMove { unit, destination }),
                            );
                        }
                        if flags & 0x40 != 0 {
                            return self.issue(
                                actor,
                                Command::Movement(Move::ExploreTo {
                                    unit,
                                    destination,
                                    ignore_future_blockers: flags & 0x1000 != 0,
                                }),
                            );
                        }
                        if flags & 0x1000 != 0 {
                            return self.issue(
                                actor,
                                Command::Movement(Move::ProjectedMove {
                                    unit,
                                    destination,
                                    known_only: flags & 1 != 0,
                                    avoid_land_danger: flags & 8 != 0,
                                }),
                            );
                        }
                        Command::Movement(Move::MoveTo { unit, destination })
                    }
                    "UNITOPERATION_SWAP_UNITS" if b["moves"] == 0 => {
                        // Held swaps replace the pending request without
                        // moving either unit. A later order can replace it.
                        if self
                            .sim
                            .state()
                            .units()
                            .get(unit)
                            .unwrap()
                            .has_pending_operation()
                        {
                            self.issue(actor, Command::Movement(Move::Cancel { unit }))?;
                        }
                        self.waiting.insert(unit, Waiting::request(a));
                        return Ok(());
                    }
                    "UNITOPERATION_SWAP_UNITS" => {
                        // The request names a tile. GetSwapUnit takes the
                        // first eligible arrival, even when a new recruit
                        // shares the target's slot (Standard 51880).
                        let command = self.sim.runtime().units_at(plot(p)).find_map(|second| {
                            let cmd = Command::Movement(Move::SwapUnits {
                                first: unit,
                                second,
                            });
                            self.sim
                                .validate(actor, &cmd)
                                .is_ok()
                                .then_some((second, cmd))
                        });
                        let Some((second, command)) = command else {
                            return self.replace_unavailable(actor, unit, a);
                        };
                        self.clear_swap_requests(unit, second);
                        command
                    }
                    "UNITOPERATION_BUILD_IMPROVEMENT" => {
                        let key = p["item"]
                            .as_str()
                            .ok_or("missing improvement")?
                            .strip_prefix("IMPROVEMENT_")
                            .ok_or("invalid improvement")?;
                        let improvement = self
                            .sim
                            .rules()
                            .improvements
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key))
                            .ok_or(format!("unknown improvement {key}"))?
                            .kind;
                        let cmd = Command::Unit(UnitOrder::ImproveTile {
                            builder: unit,
                            improvement,
                        });
                        // A Legion can request a Roman Fort inside foreign borders
                        // (Standard 43, 245910). A fresh unit drops the rejected
                        // request immediately and can still attack.
                        if let Err(c6_sim::CommandError::Rule(reason)) =
                            self.sim.validate(actor, &cmd)
                            && reason == "improvement cannot be built in this territory"
                        {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        cmd
                    }
                    "UNITOPERATION_REMOVE_IMPROVEMENT" => Command::Unit(UnitOrder::BuilderAction {
                        builder: unit,
                        action: c6_sim::BuilderAction::RemoveImprovement,
                    }),
                    "UNITOPERATION_REPAIR" => Command::Unit(UnitOrder::BuilderAction {
                        builder: unit,
                        action: c6_sim::BuilderAction::RepairImprovement,
                    }),
                    "UNITOPERATION_HARVEST_RESOURCE" | "UNITOPERATION_REMOVE_FEATURE" => {
                        let cmd = Command::Unit(UnitOrder::BuilderAction {
                            builder: unit,
                            action: if key == "UNITOPERATION_REMOVE_FEATURE" {
                                c6_sim::BuilderAction::RemoveFeature
                            } else {
                                c6_sim::BuilderAction::HarvestResource
                            },
                        });
                        // A fresh builder can attempt a harvest in its city
                        // center (Standard 46, 159883). Only a spent builder
                        // keeps an unavailable request pending.
                        let state = self.sim.state();
                        let site = state.units().get(unit).unwrap().plot;
                        if let Err(c6_sim::CommandError::Rule(reason)) =
                            self.sim.validate(actor, &cmd)
                            && (reason == "missing harvest technology"
                                || (reason == "requires a city-owned plot outside the city center"
                                    && state.city_at_plot(site).is_some()))
                        {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        cmd
                    }
                    "UNITOPERATION_SKIP_TURN" => Command::Movement(Move::SkipUnit { unit }),
                    "UNITOPERATION_FORTIFY" if b["fortify"] == 2 && b["activity"] == "d0aed661" => {
                        return Ok(());
                    }
                    "UNITOPERATION_FORTIFY"
                        if matches!(
                            self.sim.state().units().get(unit).unwrap().standing_order,
                            c6_sim::state::StandingOrder::HeldMoveTo { .. }
                        ) =>
                    {
                        Command::Movement(Move::Cancel { unit })
                    }
                    "UNITOPERATION_FORTIFY"
                        if self.sim.state().units().get(unit).unwrap().is_waiting() =>
                    {
                        return Ok(());
                    }
                    "UNITOPERATION_FORTIFY" => {
                        // A fresh Great General (Standard 336805) and galley
                        // (Standard 46, 256849) stay awake. The latter gets a
                        // separate FinishMoves call after the failed request.
                        let u = self.sim.state().units().get(unit).unwrap();
                        if !c6_sim::movement::orders::defensible(self.sim.rules(), u) {
                            return self.replace_unavailable(actor, unit, a);
                        }
                        Command::Movement(Move::FortifyUnit { unit })
                    }
                    _ => return Err(format!("untranslated {key}")),
                }
            }
            _ => return Err(format!("untranslated {key}")),
        };
        self.issue(actor, cmd)
    }
}

// Research and civic choices can precede the opening policy edit (Standard
// 45, 152363–152382). Pass those slots into activation before cities settle,
// then process the selections in order. Never cross another seat or a draw.
fn opening_slots(rows: impl Iterator<Item = Value>) -> impl Iterator<Item = Value> {
    let mut rows = rows.peekable();
    let mut pending = std::collections::VecDeque::new();
    std::iter::from_fn(move || {
        if let Some(row) = pending.pop_front() {
            return Some(row);
        }
        let row = rows.next()?;
        if row["name"] == "activate" {
            let same_seat = |r: &Value| r["owner"] == row["owner"] && r["choices"].is_null();
            let mut selections = Vec::new();
            while let Some(next) =
                rows.next_if(|r| same_seat(r) && (r["name"] == "research" || r["name"] == "civic"))
            {
                selections.push(next);
            }
            if let Some(next) = rows.next_if(|r| same_seat(r) && r["name"] == "government") {
                pending.push_back(next);
            }
            while let Some(next) = rows.next_if(|r| same_seat(r) && r["name"] == "slot_policy") {
                pending.push_back(next);
            }
            pending.extend(selections);
        }
        Some(row)
    })
}

fn main() -> Check<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: windows_game game.jsonl")?;
    replay(std::path::Path::new(&path), None)
}

fn replay(path: &std::path::Path, stop_after_save: Option<u32>) -> Check<()> {
    let mut rows = BufReader::new(std::fs::File::open(path).unwrap())
        .lines()
        .map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap());
    let header = rows.next().unwrap();
    let frame = rows.next().unwrap();
    opening::validate(&header, &frame)?;
    let sim = opening::load(&header, &frame);
    let mut game = Game::new(sim);
    game.check(&frame)?;
    let mut rows = opening_slots(raids::camp_orders(rows)).peekable();
    while let Some(row) = rows.next() {
        if stop_after_save == Some(game.frames) && game.last.is_none() {
            return Ok(());
        }
        if row["kind"] == "footer" {
            if rows.next().is_some()
                || !game.terminal
                || game.last.is_some()
                || game.frames != num(&row["frames"])
            {
                return Err("incomplete recording".into());
            }
            let v = game
                .sim
                .state()
                .victory()
                .ok_or("Windows won, simulator still running")?;
            use c6_sim::state::VictoryKind::*;
            let condition = match v.kind {
                Domination => "conquest",
                Science => "technology",
                Culture => "culture",
                Religion => "religious",
                Diplomacy => "diplomatic",
                Score => "score",
                LastStanding => "default",
            };
            if v.winner != seat(num(&row["winner"]))
                || v.turn != num(&row["turn"])
                || condition != row["condition"]
            {
                return Err(format!("Windows {row}, simulator {v:?}"));
            }
            println!(
                "Verified {} commands, {} unit results, {} saves and {v:?}",
                game.orders, game.results, game.frames
            );
            return Ok(());
        }
        if game.terminal {
            return Err("missing victory footer".into());
        }
        while matches!(
            game.sim.state().phase(),
            c6_sim::state::Phase::PolicyReview { .. }
        ) {
            game.issue(
                game.sim.state().active_player(),
                Command::FinishPolicyReview,
            )?;
        }
        if let Some(choices) = row["choices"].as_array() {
            for d in choices {
                let rng = game.sim.state().rng().gameplay;
                if rng.seed() != num(&d[1]) || rng.call_count() != num(&d[2]) {
                    return Err(format!(
                        "turn {} event {} expected draw {}, got {} after {} commands",
                        row["turn"],
                        d[0],
                        d[2],
                        rng.call_count(),
                        game.orders
                    ));
                }
                game.sim.world_mut().gameplay_rng().below(num(&d[3]));
                game.ai += 1;
            }
        }
        // DoAutomation reveals terrain before FinishMoves. The discovery
        // can consume random draws (Standard 104998), so pause at the
        // trader before checking either the call count or the result.
        let trader =
            if game.ended && row["name"] == "finish_moves" && row["unit_key"] == "UNIT_TRADER" {
                let (unit, movement) = loop {
                    let (id, moves) = game.sim.step_orders().ok_or("missing automatic trader")?;
                    if game
                        .sim
                        .state()
                        .units()
                        .get(id)
                        .is_some_and(|u| game.sim.rules().unit(u.kind).flags.is_trader)
                    {
                        break (id, moves);
                    }
                };
                let before = &row["before"];
                if game.last.is_some()
                    || game.unit(before, "UNIT_TRADER")? != unit
                    || before["moves"] != movement.q8()
                    || game.sim.state().units().get(unit).unwrap().plot != plot(before)
                {
                    return Err(format!("unexpected trader at {:?}", row["event_index"]));
                }
                Some(unit)
            } else {
                None
            };
        if let Some(calls) = row["calls"].as_u64() {
            let got = game.sim.state().rng().gameplay.call_count();
            if u64::from(got) != calls {
                return Err(format!(
                    "turn {} event {} after {} commands: expected {calls} draws, got {got}",
                    row["turn"], row["event_index"], game.orders
                ));
            }
        }
        if let Some(unit) = trader {
            game.last = Some((unit, row));
            continue;
        }
        let same_seat = |a: &Value| a["owner"] == row["owner"] && a["choices"].is_null();
        let opening = row["name"] == "activate"
            && rows.peek().is_some_and(|a| {
                (a["name"] == "slot_policy" || a["name"] == "government") && same_seat(a)
            });
        if opening || row["name"] == "slot_policy" {
            let actor = seat(num(&row["owner"]));
            let government = if opening && let Some(g) = rows.next_if(|a| a["name"] == "government")
            {
                Some(
                    game.sim
                        .rules()
                        .governments
                        .get(num(&g["choice"]) as usize)
                        .ok_or("unknown government")?
                        .kind,
                )
            } else {
                None
            };
            let mut slots = Vec::new();
            let mut first = (!opening).then(|| row.clone());
            while let Some(next) = first
                .take()
                .or_else(|| rows.next_if(|a| a["name"] == "slot_policy" && same_seat(a)))
            {
                let key = next["key"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("POLICY_")
                    .unwrap();
                let slot = num(&next["arg"]) as usize;
                let card = game
                    .sim
                    .rules()
                    .policies
                    .iter()
                    .find(|p| p.key.eq_ignore_ascii_case(key))
                    .ok_or(format!("unknown policy {key}"))?
                    .kind;
                slots.push((slot, card));
            }
            let placements = |game: &Game, slots: &[_]| {
                let state = game.sim.state();
                let player = state.players().get(actor).unwrap();
                let positions = c6_sim::progression::government::policy_positions(
                    game.sim.rules(),
                    state,
                    player,
                );
                slots
                    .iter()
                    .map(|&(slot, policy)| {
                        let position = *positions.get(slot).ok_or_else(|| {
                            format!("invalid policy slot {slot} at {}", row["event_index"])
                        })?;
                        Ok(c6_sim::state::PolicyPlacement { position, policy })
                    })
                    .collect::<Check<Vec<_>>>()
            };
            if opening {
                game.step(&row)?;
                let mut gov = government;
                let mut pending = !slots.is_empty();
                while matches!(
                    game.sim.state().phase(),
                    c6_sim::state::Phase::PolicyReview { .. }
                ) {
                    if let Some(government) = gov {
                        let cmd =
                            Command::Progression(ProgressionOrder::SetGovernment { government });
                        if game.sim.validate(actor, &cmd).is_ok() {
                            game.issue(actor, cmd)?;
                            gov = None;
                        }
                    }
                    if gov.is_none()
                        && pending
                        && let Ok(add) = placements(&game, &slots)
                    {
                        let cmd = Command::Progression(ProgressionOrder::EditPolicySlots {
                            clear: vec![],
                            add,
                        });
                        if game.sim.validate(actor, &cmd).is_ok() {
                            game.issue(actor, cmd)?;
                            pending = false;
                        }
                    }
                    game.issue(actor, Command::FinishPolicyReview)?;
                }
                if gov.is_some() || pending {
                    return Err(format!(
                        "turn {} event {} no legal policy window",
                        row["turn"], row["event_index"]
                    ));
                }
                continue;
            }
            let add = placements(&game, &slots)?;
            game.issue(
                actor,
                Command::Progression(ProgressionOrder::EditPolicySlots { clear: vec![], add }),
            )
            .map_err(|e| {
                format!(
                    "turn {} event {} after {} commands: {e}",
                    row["turn"], row["event_index"], game.orders
                )
            })?;
            continue;
        }
        if row["owner"] == 63
            && row["name"] == "research"
            && rows
                .peek()
                .is_some_and(|a| a["owner"] == 63 && a["name"] == "research")
        {
            continue;
        }
        let next = if row["type_key"] == "CITYOPERATION_BUILD" {
            rows.peek()
        } else {
            None
        };
        let returning = (row["name"] == "envoy"
            && !game.sim.state().diplomacy().levies().is_empty())
        .then(|| game.sim.snapshot());
        if let Err(e) = game.step_with_next(&row, next) {
            return Err(format!(
                "turn {} event {} after {} commands, {} AI choices and {} unit results: {e}",
                row["turn"], row["event_index"], game.orders, game.ai, game.results
            ));
        }
        if let Some(prior) = returning {
            let mut index = 0;
            while rows.peek().is_some_and(|next| {
                next["name"] == "finish_moves" && next["owner"] == row["choice"]
            }) {
                let request = rows.next().unwrap();
                let result = rows.next().ok_or("missing levy return result")?;
                game.returned_unit(&prior, index, request, &result)?;
                index += 1;
            }
        }
    }
    Err("recording ended without verified victory".into())
}

#[cfg(test)]
fn check_opening(speed: &str, saves: u32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/windows-xp2");
    let latest = root.join("full-standard/seed-42/game.jsonl");
    let trades = root.join("trades/standard-42/game.jsonl");
    let path = if speed == "standard" && latest.try_exists().unwrap() {
        latest
    } else if speed == "standard" && trades.try_exists().unwrap() {
        trades
    } else {
        root.join(format!("draws-{speed}/game.jsonl"))
    };
    replay(&path, Some(saves)).unwrap();
}

#[test]
#[ignore = "requires the private Windows recording prepared with game.py"]
fn windows_opening_standard() {
    check_opening("standard", 106);
}

#[test]
#[ignore = "requires the private Windows recording prepared with game.py"]
fn windows_opening_online() {
    check_opening("online", 22);
}

#[test]
fn only_identical_training_pairs_bind_in_report_order() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let actor = seat(0);
    let mut state = sim.snapshot();
    let mut horse = *state
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor)
        .unwrap()
        .1;
    horse.kind = c6_core::UnitKind::Horseman;
    horse.plot = PlotId::new(3);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let a = w.spawn_unit(horse);
    let b = w.spawn_unit(horse);
    let request = |id| json!({"owner": 0, "id": id, "x": 3, "y": 0});
    let bind = |s: &c6_sim::state::GameState| Game::new(Simulator::from_snapshot(s.clone()));
    let key = "UNIT_HORSEMAN";
    assert!(bind(w.state()).unit(&request(1), key).is_err());
    w.player_mut(actor)
        .unwrap()
        .training_reports
        .extend([b, a].map(|id| (CityId::new(0), horse.kind, id)));
    let mut game = bind(w.state());
    assert_eq!(game.unit(&request(1), key), Ok(b));
    assert_eq!(game.unit(&request(2), key), Ok(a));
    w.edit_unit(a, |u| u.hp -= 1);
    assert!(bind(w.state()).unit(&request(1), key).is_err());
}

#[test]
fn patronage_uses_the_recorded_individual_and_payment_yield() {
    use c6_sim::progression::great_people::{Currency, Order};
    use serde_json::json;
    for (key, yield_id, expected) in [
        ("CONFUCIUS", 5, Currency::Faith),
        ("ISAAC_NEWTON", 2, Currency::Gold),
    ] {
        let mut request = json!({
            "person": format!("GREAT_PERSON_INDIVIDUAL_{key}"),
            "fields": {"2b8aba02": yield_id},
        });
        let Command::GreatPerson(Order::Patronize(person, currency)) = patronage(&request).unwrap()
        else {
            panic!("expected paid recruitment")
        };
        assert_eq!(currency, expected);
        assert!(person.definition().unwrap().key.eq_ignore_ascii_case(key));
        request["fields"]["2b8aba02"] = json!(1);
        assert!(patronage(&request).is_err());
    }
    assert!(
        patronage(&json!({"person": "GREAT_PERSON_INDIVIDUAL_UNKNOWN", "fields":{"2b8aba02":5}}))
            .is_err()
    );
}

#[test]
fn destroy_command_distinguishes_keeping_and_razing_a_capture() {
    use c6_sim::CaptureDisposition::{Keep, Raze};
    use serde_json::json;
    for (wire, expected) in [
        ("010000000000000002000000", Keep),
        ("010000000000000003000000", Raze),
    ] {
        assert_eq!(capture_disposition(&json!(wire)), Ok(expected));
    }
    assert!(capture_disposition(&json!("010000000000000004000000")).is_err());
}

#[test]
fn city_wall_requests_resolve_to_their_construction_tiers() {
    let rules = c6_rules::Content::default().compiled();
    for (key, expected) in [
        ("WALLS", BuildingKind::AncientWalls),
        ("CASTLE", BuildingKind::MedievalWalls),
        ("STAR_FORT", BuildingKind::RenaissanceWalls),
        ("MONUMENT", BuildingKind::Monument),
    ] {
        assert_eq!(building_kind(&rules, key), Some(expected));
    }
    // Wonders share the BUILDING_ prefix and use a separate lookup.
    assert_eq!(building_kind(&rules, "GREAT_LIBRARY"), None);
}

#[test]
fn held_swap_checks_adjacency_on_its_owners_activation() {
    let sim = Simulator::new_stock(Default::default());
    let state = sim.state();
    let (id, u) = state.units().iter().next().unwrap();
    let other = PlayerId::new(if u.owner == seat(0) { 1 } else { 0 });
    let g = state.board().geometry();
    let target = |distance| {
        g.neighborhood(u.plot, 2)
            .find(|&p| g.distance(u.plot, p) == distance)
            .unwrap()
    };
    let distant = Waiting::Swap(target(2));
    assert!(distant.retain_on_activation(state, other, id));
    assert!(!distant.retain_on_activation(state, u.owner, id));
    assert!(Waiting::Swap(target(1)).retain_on_activation(state, u.owner, id));
    assert!(Waiting::Other(19).retain_on_activation(state, u.owner, id));
}

#[test]
fn explicit_cancellation_requires_the_matching_pending_request() {
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let actor = seat(0);
    let (id, _) = game
        .sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor)
        .unwrap();
    game.units.insert((actor, 1), id);
    for (name, request) in [
        ("cancel_swap", Waiting::Swap(PlotId::new(12))),
        ("cancel_build_improvement", Waiting::Other(2)),
    ] {
        let cancel = serde_json::json!({"kind":"action", "name":name, "owner":0, "unit":1});
        game.waiting.insert(id, Waiting::Other(19));
        assert!(game.step(&cancel).is_err());
        assert_eq!(game.waiting[&id].handler(), 19);
        game.waiting.insert(id, request);
        game.step(&cancel).unwrap();
        assert!(!game.waiting.contains_key(&id));
        assert!(game.step(&cancel).is_err());
    }
    assert_eq!(game.orders, 0);
}

#[test]
fn only_the_immediate_repeat_of_a_lethal_attack_queues_on_a_removed_unit() {
    use serde_json::json;

    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let id = UnitId::new(1000);
    assert!(game.sim.state().units().get(id).is_none());
    game.units.insert((seat(0), 1), id);
    let mut attack = json!({
        "kind":"action", "name":"unit_operation", "event_index":1, "owner":0, "unit":1,
        "type_key":"UNITOPERATION_MOVE_TO", "unit_key":"UNIT_WARRIOR", "handler":19,
        "flags":16, "parameters":{"x":4, "y":2, "flags":16},
        "before":{"owner":0, "id":1, "x":3, "y":2, "damage":85, "moves":512,
            "attacks":1, "activity":"047c048b", "queue":0, "front":-1}
    });
    let dead = json!({"owner":0, "id":1, "x":-9999, "y":-9999, "damage":100,
        "moves":0, "attacks":0, "activity":"6b25012e", "queue":0, "front":-1});
    game.last = Some((id, attack.clone()));
    game.step(&json!({"kind":"result","action":1,"after":dead}))
        .unwrap();

    attack["event_index"] = json!(2);
    attack["before"] = dead.clone();
    let prior = game.fallen_attack.clone();
    let mut wrong = attack.clone();
    wrong["parameters"]["x"] = json!(5);
    assert!(game.step(&wrong).is_err());
    assert!(game.step(&attack).is_err());

    game.fallen_attack = prior;
    game.step(&attack).unwrap();
    let pending = game.last.clone();
    assert!(
        game.step(&json!({"kind":"result","action":2,"after":dead}))
            .is_err()
    );
    game.last = pending;
    let mut queued = dead;
    queued["queue"] = json!(1);
    queued["front"] = json!(19);
    game.step(&json!({"kind":"result","action":2,"after":queued}))
        .unwrap();
    assert_eq!(game.results, 2);
    assert!(game.waiting.get(&id) == Some(&Waiting::Other(19)));
    game.step(&json!({"kind":"action","name":"cancel_move","owner":0,"unit":1}))
        .unwrap();
    assert!(game.waiting.get(&id).is_none());
    assert_eq!(game.orders, 0);
}

#[test]
fn swap_clears_only_the_participating_formations_requests() {
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let [first, second, other] = {
        let mut ids = game.sim.state().units().iter().map(|(id, _)| id);
        std::array::from_fn(|_| ids.next().unwrap())
    };
    game.mission_without_order.insert(first);
    game.waiting.insert(second, Waiting::Other(19));
    game.waiting.insert(other, Waiting::Other(19));
    game.clear_swap_requests(first, second);
    assert!(!game.mission_without_order.contains(&first));
    assert!(!game.waiting.contains_key(&second));
    assert!(game.waiting.contains_key(&other));
}

#[test]
fn replacement_after_a_swap_uses_the_chariots_current_allowance() {
    use c6_core::MovementPoints;
    use c6_rules::{Feature, Terrain};
    let sim = Simulator::new_stock(Default::default());
    let actor = seat(0);
    let (unit, u) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap();
    for (feature, remaining, queued) in [
        (Feature::Woods, 2, false),
        (Feature::Woods, 1, true),
        (Feature::None, 2, true),
    ] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_terrain(u.plot, Terrain::Grassland, false);
        w.set_feature(u.plot, feature);
        w.edit_unit(unit, |u| {
            u.kind = c6_core::UnitKind::HeavyChariot;
            u.has_moved = true;
            u.movement_start = MovementPoints::from_whole(3);
            u.movement = MovementPoints::from_whole(remaining);
        });
        let mut game = Game::new(Simulator::from_snapshot(state));
        game.replace_unavailable(
            actor,
            unit,
            &serde_json::json!({"type_key": "UNITOPERATION_MOVE_TO", "handler": 19}),
        )
        .unwrap();
        assert_eq!(game.waiting.get(&unit) == Some(&Waiting::Other(19)), queued);
    }
}

#[test]
fn exhausted_unit_replaces_an_active_route_with_a_queued_current_tile_move() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let mut state = sim.snapshot();
    let (id, u) = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == seat(0) && u.kind == c6_core::UnitKind::Warrior)
        .unwrap();
    let g = state.board().geometry();
    let c = g.coord(u.plot);
    let destination = g.neighborhood(u.plot, 1).find(|&p| p != u.plot).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).edit_unit(id, |u| {
        u.movement = c6_core::MovementPoints::ZERO;
        u.has_moved = true;
        u.standing_order = c6_sim::state::StandingOrder::MoveTo {
            destination,
            allow_attack: false,
        };
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    game.units.insert((seat(0), 1), id);
    let mut unit = json!({
        "owner": 0, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 0,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "490cc8e1",
        "queue": 1, "front": 19,
    });
    game.step(&json!({
        "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
        "type_key": "UNITOPERATION_MOVE_TO", "unit_key": "UNIT_WARRIOR",
        "handler": 19, "parameters": {"x": c.x, "y": c.y}, "before": unit,
    }))
    .unwrap();
    unit["activity"] = json!("6b25012e");
    game.step(&json!({"kind":"result", "action":1, "after":unit}))
        .unwrap();
    assert!(
        !game
            .sim
            .state()
            .units()
            .get(id)
            .unwrap()
            .has_pending_operation()
    );
    assert!(game.waiting.get(&id) == Some(&Waiting::Other(19)));
}

#[cfg(test)]
fn missionary_on_open_ground(moves: u32) -> (c6_sim::state::GameState, UnitId) {
    use c6_core::MovementPoints;
    let mut sim = Simulator::new_stock(Default::default());
    let settler = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == seat(0) && u.kind == c6_core::UnitKind::Settler)
        .unwrap()
        .0;
    sim.execute(
        seat(0),
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    let home = sim.state().cities().iter().next().unwrap().0;
    let mut state = sim.snapshot();
    let (id, _) = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == seat(0) && u.kind == c6_core::UnitKind::Warrior)
        .unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let religion = w.insert_religion(c6_sim::state::Religion {
        id: c6_core::ReligionId::NONE,
        founder: seat(0),
        holy_city: home,
        founder_belief: c6_core::BeliefId::Tithe,
        follower_belief: c6_core::BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    });
    w.move_unit(id, PlotId::new(3));
    w.edit_unit(id, |u| {
        u.religion = Some(religion);
        u.kind = c6_core::UnitKind::Missionary;
        u.movement_start = MovementPoints::from_whole(6);
        u.movement = MovementPoints::from_whole(moves);
        u.has_moved = moves < 6;
        u.charges = 3;
    });
    (state, id)
}

#[test]
fn condemn_heretic_removes_the_missionary_and_preserves_the_archers_activity() {
    use serde_json::json;
    let (mut state, missionary) = missionary_on_open_ground(4);
    let actor = seat(1);
    let archer = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap()
        .0;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    w.set_met(actor, seat(0));
    w.set_war(actor, seat(0), true);
    w.player_mut(actor).unwrap().set_human_difficulty(None);
    w.move_unit(archer, PlotId::new(3));
    w.edit_unit(archer, |u| {
        u.kind = c6_core::UnitKind::Archer;
        u.standing_order = c6_sim::state::StandingOrder::Skip;
        u.movement = c6_core::MovementPoints::from_whole(2);
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    game.units.insert((actor, 1), archer);
    let mut unit = json!({
        "owner":1, "id":1, "x":3, "y":0, "damage":0, "moves":512,
        "attacks":1, "fortify":0, "embarked":0, "activity":"047c048b",
        "queue":0, "front":-1,
    });
    game.step(&json!({
        "kind":"action","name":"unit_command","event_index":1,"owner":1,
        "type_key":"UNITCOMMAND_CONDEMN_HERETIC","unit_key":"UNIT_ARCHER",
        "handler":9,"parameters":null,"before":unit,
    }))
    .unwrap();
    unit["moves"] = json!(0);
    game.step(&json!({"kind":"result","action":1,"after":unit}))
        .unwrap();
    assert!(game.sim.state().units().get(missionary).is_none());
}

#[test]
fn unavailable_missionary_operation_waits_only_after_spending_movement() {
    use serde_json::json;
    for (key, handler, moves) in [
        ("UNITOPERATION_REMOVE_HERESY", 29, 6),
        ("UNITOPERATION_REMOVE_HERESY", 29, 5),
        ("UNITOPERATION_REMOVE_HERESY", 29, 0),
        ("UNITOPERATION_SPREAD_RELIGION", 38, 6),
        ("UNITOPERATION_SPREAD_RELIGION", 38, 5),
        ("UNITOPERATION_SPREAD_RELIGION", 38, 0),
    ] {
        let (state, id) = missionary_on_open_ground(moves);
        let mut game = Game::new(Simulator::from_snapshot(state));
        game.units.insert((seat(0), 1), id);
        let mut unit = json!({
            "owner": 0, "id": 1, "x": 3, "y": 0, "damage": 0, "moves": moves * 256,
            "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
            "queue": 0, "front": -1,
        });
        game.step(&json!({
            "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
            "type_key": key, "unit_key": "UNIT_MISSIONARY",
            "handler": handler, "parameters": null, "before": unit,
        }))
        .unwrap();
        if moves < 6 {
            unit["queue"] = json!(1);
            unit["front"] = json!(handler);
        }
        game.step(&json!({"kind":"result", "action":1, "after":unit}))
            .unwrap();
        assert_eq!(game.sim.state().units().get(id).unwrap().charges, 3);
    }
}

#[test]
fn empty_ranged_target_preserves_an_unspent_archer_and_checks_the_result() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let mut state = sim.snapshot();
    let actor = seat(0);
    let archer = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap()
        .0;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Row zero has identical plot indices on Duel and Small maps.
    let [start, empty] = [3, 4].map(PlotId::new);
    for p in [start, empty] {
        w.set_terrain(p, c6_rules::Terrain::Grassland, false);
        w.set_feature(p, c6_rules::Feature::None);
    }
    w.move_unit(archer, start);
    w.edit_unit(archer, |u| u.kind = c6_core::UnitKind::Archer);
    w.update_player_sight(actor, |p, _, _| {
        for plot in [start, empty] {
            p.discovered.insert(plot.index());
            p.visible.insert(plot.index());
        }
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    let cmd = Command::Combat(c6_sim::CombatOrder::RangeAttack {
        attacker: archer,
        plot: empty,
    });
    assert!(
        matches!(game.sim.validate(actor, &cmd), Err(c6_sim::CommandError::Combat(reason)) if reason == "NoValidTarget")
    );
    let unit = json!({
        "owner": 0, "id": 1, "x": 3, "y": 0, "damage": 0, "moves": 512,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
        "queue": 0, "front": -1,
    });
    let request = json!({
        "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
        "type_key": "UNITOPERATION_RANGE_ATTACK", "unit_key": "UNIT_ARCHER",
        "handler": 26, "parameters": {"x": 4, "y": 0}, "before": unit,
    });
    let mut result = json!({"kind":"result", "action":1, "after":unit});
    game.step(&request).unwrap();
    game.step(&result).unwrap();
    assert_eq!(game.orders, 0);
    game.step(&request).unwrap();
    result["after"]["attacks"] = json!(0);
    assert!(game.step(&result).is_err());
}

#[test]
fn blocked_shot_after_moving_replaces_the_route_and_survives_finish_moves() {
    use c6_core::MovementPoints;
    use c6_rules::{Feature, Terrain};
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let actor = seat(0);
    let mut state = sim.snapshot();
    let warrior = |owner| {
        state
            .units()
            .iter()
            .find(|(_, u)| u.owner == owner && u.kind == c6_core::UnitKind::Warrior)
            .unwrap()
            .0
    };
    let archer = warrior(actor);
    let target = warrior(seat(1));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [start, ridge, goal] = [3, 4, 5].map(PlotId::new);
    for plot in [start, ridge, goal] {
        w.set_terrain(plot, Terrain::Grassland, plot == ridge);
        w.set_feature(plot, Feature::None);
    }
    w.set_war(actor, seat(1), true);
    w.move_unit(archer, start);
    w.move_unit(target, goal);
    w.edit_unit(archer, |u| {
        u.kind = c6_core::UnitKind::Archer;
        u.movement = MovementPoints::ONE;
        u.has_moved = true;
        u.standing_order = c6_sim::state::StandingOrder::MoveTo {
            destination: ridge,
            allow_attack: false,
        };
    });
    w.update_player_sight(actor, |p, _, _| {
        for plot in [start, ridge, goal] {
            p.discovered.insert(plot.index());
            p.visible.insert(plot.index());
        }
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    let cmd = Command::Combat(c6_sim::CombatOrder::RangeAttack {
        attacker: archer,
        plot: goal,
    });
    assert!(
        matches!(game.sim.validate(actor, &cmd), Err(c6_sim::CommandError::Combat(reason)) if reason == "CannotAttack")
    );
    let mut unit = json!({
        "owner": 0, "id": 1, "x": 3, "y": 0, "damage": 0, "moves": 256,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "490cc8e1",
        "queue": 1, "front": 19,
    });
    game.step(&json!({
        "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
        "type_key": "UNITOPERATION_RANGE_ATTACK", "unit_key": "UNIT_ARCHER",
        "handler": 26, "parameters": {"x": 5, "y": 0}, "before": unit,
    }))
    .unwrap();
    unit["activity"] = json!("6b25012e");
    unit["front"] = json!(26);
    game.step(&json!({"kind": "result", "action": 1, "after": unit}))
        .unwrap();
    game.step(&json!({
        "kind": "action", "name": "finish_moves", "event_index": 2,
        "owner": 0, "unit_key": "UNIT_ARCHER", "before": unit,
    }))
    .unwrap();
    unit["moves"] = json!(0);
    game.step(&json!({"kind": "result", "action": 2, "after": unit}))
        .unwrap();
    assert_eq!(game.sim.state().units().get(target).unwrap().hp, 100);
}

// Standard 44, 279180. A voluntary disband returns a null unit result.
#[test]
fn delete_command_removes_the_unit_before_the_result() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let actor = sim.state().active_player();
    let (unit, warrior) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap();
    let c = sim.state().board().geometry().coord(warrior.plot);
    let before = json!({
        "owner":0, "id":1, "x":c.x, "y":c.y, "damage":0, "moves":512,
        "attacks":1, "fortify":0, "embarked":0, "activity":"6b25012e", "queue":0, "front":-1,
    });
    let mut game = Game::new(sim);
    game.units.insert((actor, 1), unit);
    game.step(&json!({
        "kind":"action","name":"unit_command","event_index":1,"owner":0,
        "type_key":"UNITCOMMAND_DELETE","unit_key":"UNIT_WARRIOR","before":before,
    }))
    .unwrap();
    assert!(game.sim.state().units().get(unit).is_none());
    game.step(&json!({"kind":"result","action":1,"after":null}))
        .unwrap();
    assert_eq!((game.orders, game.results), (1, 1));
}

#[test]
fn promotion_cancels_unstarted_and_active_moves_with_distinct_activities() {
    use c6_sim::state::StandingOrder::{MoveTo, QueuedMoveTo};
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let actor = sim.state().active_player();
    let (unit, warrior) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap();
    let c = sim.state().board().geometry().coord(warrior.plot);
    let destination = PlotId::new(3);
    for (order, activity) in [
        (c6_sim::state::StandingOrder::None, "6b25012e"),
        (
            QueuedMoveTo {
                destination,
                allow_attack: true,
            },
            "6b25012e",
        ),
        (
            MoveTo {
                destination,
                allow_attack: true,
            },
            "490cc8e1",
        ),
    ] {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_unit(unit, |u| {
                u.xp = u.xp_for_next_level();
                u.standing_order = order;
            });
        let mut game = Game::new(Simulator::from_snapshot(state));
        game.units.insert((actor, 1), unit);
        let current_tile = order == c6_sim::state::StandingOrder::None;
        if current_tile {
            game.waiting.insert(unit, Waiting::Other(19));
        }
        let mut before = json!({
            "owner": 0, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 512,
            "attacks": 1, "fortify": 0, "embarked": 0, "activity": activity, "queue": 0, "front": -1,
        });
        game.step(&json!({
            "kind": "action", "name": "unit_command", "event_index": 1, "owner": 0,
            "type_key": "UNITCOMMAND_PROMOTE", "unit_key": "UNIT_WARRIOR", "before": before,
            "parameters": {"item": "PROMOTION_BATTLECRY"}
        }))
        .unwrap();
        before["moves"] = json!(0);
        game.step(&json!({"kind":"result", "action": 1, "after":before}))
            .unwrap();
        assert_eq!(game.orders, if current_tile { 1 } else { 2 });
        assert!(!game.waiting.contains_key(&unit));
    }
}

#[test]
fn a_denouncement_records_the_issuer_once_and_requires_contact() {
    use serde_json::json;
    let (actor, target) = (seat(0), seat(1));
    let mut state = Simulator::new_stock(Default::default()).snapshot();
    let request = json!({
        "kind":"action", "name":"denounce", "owner":0, "choice":1, "flag":1
    });
    assert!(
        Game::new(Simulator::from_snapshot(state.clone()))
            .step(&request)
            .is_err()
    );
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_met(actor, target);
    let mut game = Game::new(Simulator::from_snapshot(state));
    let mut unknown = request.clone();
    unknown["flag"] = json!(0);
    assert!(game.step(&unknown).is_err());
    game.step(&request).unwrap();
    let s = game.sim.state();
    assert_eq!(
        s.diplomacy().get(actor, target).history.denounced_on,
        Some(s.turn())
    );
    assert_eq!(s.diplomacy().get(target, actor).history.denounced_on, None);
    assert!(game.step(&request).is_err());
    assert_eq!(game.orders, 1);
}

#[test]
fn a_suzerain_war_verifies_the_automatic_join_without_a_second_command() {
    use c6_sim::state::diplomacy::WarCause;
    use serde_json::json;
    let mut state = Simulator::new_stock(Default::default()).snapshot();
    let (actor, target, ally) = (seat(0), seat(1), seat(2));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(actor, target);
    w.set_met(actor, ally);
    w.add_envoys(actor, ally, 3);
    let mut game = Game::new(Simulator::from_snapshot(state));
    let declare = |owner, arg| {
        json!({
            "kind": "action", "name": "declare_war", "owner": owner, "choice": 1, "arg": arg
        })
    };
    let join = declare(2, 1348783716);
    assert!(game.step(&join).is_err());
    assert!(game.step(&declare(0, -1)).is_err());
    game.step(&declare(0, 1133958949)).unwrap();
    assert_eq!(
        game.sim.state().diplomacy().war_cause(actor, target),
        Some(WarCause::Surprise)
    );
    game.step(&join).unwrap();
    assert_eq!(game.orders, 1);
}

#[test]
fn opposing_city_states_can_each_declare_the_same_war() {
    use serde_json::json;
    let mut state = Simulator::new_stock(Default::default()).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for a in 0..4 {
        for b in 0..a {
            w.set_met(seat(a), seat(b));
        }
    }
    w.add_envoys(seat(0), seat(2), 3);
    w.add_envoys(seat(1), seat(3), 3);
    let mut game = Game::new(Simulator::from_snapshot(state));
    let declare = |owner, target, arg| {
        json!({
            "kind":"action", "name":"declare_war", "owner":owner, "choice":target, "arg":arg
        })
    };
    game.step(&declare(0, 1, 1133958949)).unwrap();
    // Only the second city-state's response survives in the relationship.
    let d = game.sim.state().diplomacy();
    assert_eq!(d.get(seat(3), seat(2)).initiated_war, None);
    for (actor, target) in [(2, 1), (3, 2), (3, 0), (2, 3)] {
        let request = declare(actor, target, 1348783716);
        game.step(&request).unwrap();
        assert!(game.step(&request).is_err());
    }
    assert_eq!(game.orders, 1);
}

#[test]
fn peace_with_a_city_state_checks_the_patrons_follower_once() {
    use serde_json::json;
    let mut state = Simulator::new_stock(Default::default()).snapshot();
    let (patron, ally, target) = (seat(0), seat(2), seat(3));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(patron, ally);
    w.add_envoys(patron, ally, 3);
    for actor in [patron, ally] {
        w.set_met(actor, target);
        w.set_war(actor, target, true);
    }
    w.set_turn(20);
    let mut game = Game::new(Simulator::from_snapshot(state));
    let peace = |owner, choice| {
        json!({
            "kind":"action", "name":"make_peace", "owner":owner, "choice":choice, "flag":0
        })
    };
    assert!(game.step(&peace(2, 3)).is_err());
    let mut unknown = peace(0, 3);
    unknown["flag"] = json!(1);
    assert!(game.step(&unknown).is_err());
    game.step(&peace(0, 3)).unwrap();
    for actor in [patron, ally] {
        assert!(!game.sim.state().is_at_war(actor, target));
    }
    assert!(game.step(&peace(2, 1)).is_err());
    game.step(&peace(2, 3)).unwrap();
    assert!(game.step(&peace(2, 3)).is_err());
    assert_eq!(game.orders, 1);
}

#[test]
fn envoy_return_checks_the_replacements_movement_and_draws() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let mut state = sim.state().clone();
    let (actor, commander, city_state) = (seat(0), seat(1), seat(2));
    let (old, warrior) = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == commander && sim.rules().unit(u.kind).key == "warrior")
        .unwrap();
    let c = state.board().geometry().coord(warrior.plot);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(actor, city_state);
    w.set_met(commander, city_state);
    w.add_envoys(commander, city_state, 3);
    w.add_envoys(actor, city_state, 2);
    w.player_mut(actor).unwrap().set_envoys_available(1);
    w.add_levy(c6_sim::state::diplomacy::Levy {
        commander,
        city_state,
        counter_active: true,
        units: vec![old],
        expires: 30,
    });
    let mut game = Game::new(Simulator::from_snapshot(state.clone()));
    game.issue(
        actor,
        Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy { city_state }),
    )
    .unwrap();
    let id = game
        .sim
        .state()
        .units()
        .iter()
        .find(|(id, u)| u.owner == city_state && state.units().get(*id).is_none())
        .unwrap()
        .0;
    let calls = game.sim.state().rng().gameplay.call_count();
    game.units.insert((city_state, 1), id);
    let before = json!({
        "owner": 2, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 512,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
        "queue": 0, "front": -1,
    });
    let request = json!({"kind":"action", "name":"finish_moves", "unit_key":"UNIT_WARRIOR",
        "event_index":1, "before":before, "calls":calls});
    let mut reply = json!({"kind":"result", "action":1, "after":before, "calls":calls});
    reply["after"]["moves"] = json!(0);
    let mut bad = request.clone();
    bad["calls"] = json!(calls + 1);
    assert!(game.returned_unit(&state, 0, bad, &reply).is_err());
    let mut bad = request.clone();
    bad["before"]["moves"] = json!(256);
    assert!(game.returned_unit(&state, 0, bad, &reply).is_err());
    game.returned_unit(&state, 0, request, &reply).unwrap();
    assert_eq!((game.orders, game.results), (1, 1));
}

#[test]
fn city_center_harvest_leaves_a_fresh_builder_idle() {
    use serde_json::json;
    let mut sim = Simulator::new_stock(Default::default());
    let actor = sim.state().active_player();
    let find = |kind| {
        sim.state()
            .units()
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == kind)
            .unwrap()
            .0
    };
    let settler = find(c6_core::UnitKind::Settler);
    let builder = find(c6_core::UnitKind::Warrior);
    let site = sim.state().units().get(settler).unwrap().plot;
    sim.execute(
        actor,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.move_unit(builder, site);
    w.edit_unit(builder, |u| {
        u.kind = c6_core::UnitKind::Builder;
        u.charges = 3;
    });
    let c = state.board().geometry().coord(site);
    let mut game = Game::new(Simulator::from_snapshot(state));
    game.units.insert((actor, 1), builder);
    let before = json!({
        "owner": 0, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 512,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
        "queue": 0, "front": -1,
    });
    let request = json!({
        "kind":"action", "name":"unit_operation", "event_index":1, "owner":0,
        "unit_key":"UNIT_BUILDER", "type_key":"UNITOPERATION_HARVEST_RESOURCE",
        "handler":16, "before":before,
    });
    let mut reply = json!({"kind":"result","action":1,"after":before});
    game.step(&request).unwrap();
    game.step(&reply).unwrap();
    assert_eq!(game.sim.state().units().get(builder).unwrap().charges, 3);
    assert_eq!((game.orders, game.results), (0, 1));
    game.step(&request).unwrap();
    reply["after"]["queue"] = json!(1);
    reply["after"]["front"] = json!(16);
    assert!(game.step(&reply).is_err());
}

#[test]
fn unavailable_fortify_keeps_fresh_units_awake() {
    use c6_core::MovementPoints;
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    for (kind, key, moves, damage) in [
        (c6_core::UnitKind::GreatGeneral, "UNIT_GREAT_GENERAL", 4, 0),
        (c6_core::UnitKind::Galley, "UNIT_GALLEY", 3, 86),
    ] {
        let mut state = sim.snapshot();
        let (id, u) = state
            .units()
            .iter()
            .find(|(_, u)| u.owner == seat(0) && u.kind == c6_core::UnitKind::Warrior)
            .unwrap();
        let site = u.plot;
        let c = state.board().geometry().coord(site);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if kind == c6_core::UnitKind::Galley {
            w.set_terrain(site, c6_rules::Terrain::Coast, false);
        }
        w.edit_unit(id, |u| {
            u.kind = kind;
            u.hp -= damage;
            u.movement_start = MovementPoints::from_whole(moves);
            u.movement = u.movement_start;
        });
        let mut game = Game::new(Simulator::from_snapshot(state));
        game.units.insert((seat(0), 1), id);
        let before = json!({
            "owner": 0, "id": 1, "x": c.x, "y": c.y, "damage": damage, "moves": moves * 256,
            "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
            "queue": 0, "front": -1,
        });
        let request = json!({
            "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
            "unit_key": key, "type_key": "UNITOPERATION_FORTIFY",
            "handler": 12, "before": before,
        });
        let mut reply = json!({"kind": "result", "action": 1, "after": before});
        game.step(&request).unwrap();
        game.step(&reply).unwrap();
        assert_eq!((game.orders, game.results), (0, 1));
        game.step(&request).unwrap();
        reply["after"]["fortify"] = json!(1);
        assert!(game.step(&reply).is_err());
    }
}

#[test]
fn empty_pillage_is_rejected_and_the_result_is_still_checked() {
    use serde_json::json;
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let s = game.sim.state();
    let (id, unit) = s
        .units()
        .iter()
        .find(|(_, u)| {
            u.owner == s.active_player() && game.sim.rules().unit(u.kind).key == "warrior"
        })
        .unwrap();
    let c = s.board().geometry().coord(unit.plot);
    let before = json!({
        "owner": 0, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 512,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
        "queue": 0, "front": -1,
    });
    game.units.insert((unit.owner, 1), id);
    let request = json!({
        "kind": "action", "name": "unit_operation", "event_index": 1, "owner": 0,
        "unit_key": "UNIT_WARRIOR", "type_key": "UNITOPERATION_PILLAGE",
        "handler": 23, "before": before,
    });
    let mut reply = json!({"kind": "result", "action": 1, "after": before});
    game.step(&request).unwrap();
    game.step(&reply).unwrap();
    assert_eq!(game.orders, 0);
    assert_eq!(game.results, 1);
    game.step(&request).unwrap();
    reply["after"]["moves"] = json!(0);
    assert!(game.step(&reply).is_err());
}

#[test]
fn civic_votes_preserve_pending_orders_and_require_a_discovery_to_append() {
    use serde_json::json;
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let actor = game.sim.state().active_player();
    let laws = json!("CIVIC_CODE_OF_LAWS");
    let queue = std::slice::from_ref(&laws);
    game.civic_orders(actor, queue).unwrap();
    game.civic_orders(actor, queue).unwrap();
    assert_eq!(game.orders, 0);
    assert!(
        game.civic_orders(actor, &[json!("CIVIC_FOREIGN_TRADE")])
            .unwrap_err()
            .contains("unexpected civic queue")
    );
    assert_eq!(
        game.civic_orders(actor, &[laws.clone(), laws]).unwrap_err(),
        "missing discovery for civic vote"
    );
    assert_eq!(game.orders, 0);
}

#[test]
fn a_lone_civic_switch_waits_for_the_explicit_order() {
    use serde_json::json;
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    game.step(&json!({
        "kind": "action", "owner": 0, "name": "deactivate",
        "civic_queue": ["CIVIC_FOREIGN_TRADE"]
    }))
    .unwrap();
    assert!(game.ended);
    assert_eq!(game.orders, 0);
}

#[test]
fn founding_pairs_the_prophet_with_the_same_players_beliefs() {
    use serde_json::json;
    let mut game = Game::new(Simulator::new_stock(Default::default()));
    let choice =
        json!({"owner": 4, "choice": 2, "beliefs": ["BELIEF_CHORAL_MUSIC", "BELIEF_CATHEDRAL"]});
    let prophet = UnitId::new(9);
    let mut op = json!({"owner": 3, "type_key": "UNITOPERATION_FOUND_RELIGION"});
    game.last = Some((prophet, op.clone()));
    assert!(game.founding_order(&choice).is_err());
    op["owner"] = json!(4);
    game.last = Some((prophet, op));
    let rules = game.sim.rules();
    assert_eq!(
        game.founding_order(&choice).unwrap(),
        Command::Religion(c6_sim::ReligionOrder::FoundReligionAs {
            prophet,
            kind: c6_rules::ReligionKind::Catholicism,
            custom_name: None,
            follower_belief: rules.belief_by_collection_index(29).unwrap(),
            founder_belief: rules.belief_by_collection_index(31).unwrap(),
        })
    );
}

#[test]
fn opening_policy_slots_can_follow_research_and_civic_choices() {
    use serde_json::json;
    let activation = json!({"name":"activate","owner":0});
    let research = json!({"name":"research","owner":0});
    let civic = json!({"name":"civic","owner":0});
    let first = json!({"name":"slot_policy","owner":0,"arg":0});
    let second = json!({"name":"slot_policy","owner":0,"arg":1});
    let government = json!({"name":"government","owner":0,"choice":3});
    let changes = [
        activation.clone(),
        civic.clone(),
        government.clone(),
        first.clone(),
    ];
    assert_eq!(
        opening_slots(changes.into_iter()).collect::<Vec<_>>(),
        [activation.clone(), government, first.clone(), civic.clone()]
    );
    let input = [
        activation.clone(),
        research.clone(),
        civic.clone(),
        first.clone(),
        second.clone(),
    ];
    assert_eq!(
        opening_slots(input.into_iter()).collect::<Vec<_>>(),
        [activation.clone(), first.clone(), second, research, civic]
    );

    for barrier in [
        json!({"name":"research","owner":1}),
        json!({"name":"civic","owner":0,"choices":[[1,2,3,4]]}),
        json!({"name":"unit_operation","owner":0}),
    ] {
        let rows = [activation.clone(), barrier, first.clone()];
        assert!(opening_slots(rows.clone().into_iter()).eq(rows));
    }
}

#[test]
fn recruitment_confirms_the_automatic_claim_once_on_the_correct_turn() {
    use serde_json::json;
    let mut state = Simulator::new_stock(Default::default()).snapshot();
    let person = individual(&json!("GREAT_PERSON_INDIVIDUAL_SIMON_PETER")).unwrap();
    let turn = state.turn();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .great_people_mut()
        .past
        .push(c6_sim::state::great_people::Past {
            cost: 60,
            person,
            turn,
            recipient: Some((seat(0), UnitId::new(1))),
        });
    let mut game = Game::new(Simulator::from_snapshot(state));
    let request = |owner, turn, name| {
        json!({
            "kind":"action", "name":"recruit_person", "owner":owner, "turn":turn,
            "key":format!("GREAT_PERSON_INDIVIDUAL_{name}")
        })
    };
    assert!(game.step(&request(1, turn, "SIMON_PETER")).is_err());
    assert!(game.step(&request(0, turn + 1, "SIMON_PETER")).is_err());
    assert!(game.step(&request(0, turn, "CONFUCIUS")).is_err());
    let correct = request(0, turn, "SIMON_PETER");
    game.step(&correct).unwrap();
    assert!(game.step(&correct).is_err());
    assert_eq!(game.orders, 0);
}

#[test]
fn city_strike_selects_the_defender_at_the_requested_plot() {
    use serde_json::json;
    let sim = Simulator::new_stock(Default::default());
    let mut state = sim.snapshot();
    let (actor, enemy) = (seat(0), seat(1));
    let find = |owner, kind| {
        state
            .units()
            .iter()
            .find(|(_, u)| u.owner == owner && u.kind == kind)
            .unwrap()
            .0
    };
    let settler = find(actor, c6_core::UnitKind::Settler);
    let defender = find(enemy, c6_core::UnitKind::Warrior);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Plot indices agree across map sizes on the first row.
    let [site, target, fort, far] = [3, 4, 5, 6].map(PlotId::new);
    for p in [site, target, fort, far] {
        w.set_terrain(p, c6_rules::Terrain::Grassland, false);
        w.set_feature(p, c6_rules::Feature::None);
    }
    w.move_unit(settler, site);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let city = state.cities().iter().next().unwrap().0;
    let mut w = state.world_mut(&mut context);
    w.edit_city(city, |c| {
        c.outer_max_hp = 100;
        c.outer_hp = 100;
        c.strikes_remaining = 1;
    });
    w.set_met(actor, enemy);
    w.set_war(actor, enemy, true);
    c6_sim::economy::complete_item(
        sim.rules(),
        &mut w,
        sim.runtime(),
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Encampment,
            plot: fort,
        },
    );
    let district = w.state().board().district(fort).unwrap();
    w.move_unit(defender, target);
    let mut remote = w.state().units().get(defender).unwrap().clone();
    remote.plot = far;
    let other = w.spawn_unit(remote);
    let mut game = Game::new(Simulator::from_snapshot(state));
    let strike = |x| {
        json!({
            "kind":"action","name":"city_command","owner":0,"city":65536,
            "type_key":"CITYCOMMAND_RANGE_ATTACK","parameters":{"x":x,"y":0}
        })
    };
    assert!(game.step(&strike(2)).is_err());
    game.step(&strike(6)).unwrap();
    let s = game.sim.state();
    assert!(s.units().get(other).unwrap().hp < 100);
    assert_eq!(s.units().get(defender).unwrap().hp, 100);
    assert_eq!(s.cities().get(city).unwrap().strikes_remaining, 1);
    assert_eq!(s.districts().get(district).unwrap().strikes_remaining, 0);
    assert!(game.step(&strike(6)).is_err());
    game.step(&strike(4)).unwrap();
    assert!(game.sim.state().units().get(defender).unwrap().hp < 100);
    assert_eq!(
        game.sim
            .state()
            .cities()
            .get(city)
            .unwrap()
            .strikes_remaining,
        0
    );
}

#[test]
fn rebellion_releases_the_old_city_key_before_the_first_free_city_order() {
    let mut sim = Simulator::new_stock(Default::default());
    let actor = sim.state().active_player();
    let (settler, site) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Settler)
        .map(|(id, u)| (id, u.plot))
        .unwrap();
    sim.execute(
        actor,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let city = state.cities().iter().next().unwrap().0;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_city(city, |c| {
        c.set_loyalty_q8(1);
        c.military_loyalty = -40;
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    assert_eq!(game.city(actor, 1, Some(site)).unwrap(), city);
    for _ in 0..game.sim.state().players().slot_count() {
        let active = game.sim.state().active_player();
        game.issue(active, Command::ForceEndTurn).unwrap();
        if game.sim.state().cities().get(city).unwrap().owner != actor {
            break;
        }
    }
    let free = game.sim.state().cities().get(city).unwrap().owner;
    assert_eq!(
        game.sim.state().players().get(free).unwrap().kind,
        c6_sim::state::PlayerKind::FreeCities
    );
    assert!(!game.cities.contains_key(&(actor, 1)));
    assert_eq!(game.city(free, 1, None).unwrap(), city);
    assert_eq!(game.city(free, 1, Some(site)).unwrap(), city);
    assert!(game.city(free, 2, Some(site)).is_err());
    assert!(game.city(actor, 1, Some(site)).is_err());

    for _ in 0..game.sim.state().players().slot_count() {
        let active = game.sim.state().active_player();
        if active == free {
            break;
        }
        game.issue(active, Command::ForceEndTurn).unwrap();
    }
    let build = |city: u32, item: &str| {
        serde_json::json!({
            "kind":"action", "name":"city_operation", "step":3, "owner":free.index(),
            "city":city, "type_key":"CITYOPERATION_BUILD", "parameters":{"item":item}
        })
    };
    let walls = build(1, "BUILDING_WALLS");
    let replacement = build(1, "UNIT_SLINGER");
    assert!(
        game.step(&walls)
            .unwrap_err()
            .contains("missing prerequisite technology")
    );
    assert!(
        game.step_with_next(&walls, Some(&build(2, "UNIT_SLINGER")))
            .is_err()
    );
    game.step_with_next(&walls, Some(&replacement)).unwrap();
    assert!(
        game.sim
            .state()
            .cities()
            .get(city)
            .unwrap()
            .queue
            .is_empty()
    );
    game.step(&replacement).unwrap();
}

#[test]
fn foreign_fort_request_preserves_the_legions_charge_and_movement() {
    use serde_json::json;
    let mut sim = Simulator::new_stock(Default::default());
    let settler = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == seat(0) && u.kind == c6_core::UnitKind::Settler)
        .unwrap()
        .0;
    sim.execute(
        seat(0),
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    )
    .unwrap();
    let legion = sim
        .rules()
        .units
        .iter()
        .find(|d| d.key == "roman_legion")
        .unwrap()
        .kind;
    let mut state = sim.snapshot();
    let actor = seat(1);
    let id = state
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Warrior)
        .unwrap()
        .0;
    let city = state.cities().iter().next().unwrap().1;
    let site = city
        .territory
        .iter()
        .copied()
        .find(|&p| p != city.plot && !state.units().iter().any(|(_, u)| u.plot == p))
        .unwrap();
    let c = state.board().geometry().coord(site);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    w.set_war(actor, seat(0), true);
    w.set_terrain(site, c6_rules::Terrain::Plains, true);
    w.move_unit(id, site);
    w.edit_unit(id, |u| {
        u.kind = legion;
        u.charges = 1;
    });
    let mut game = Game::new(Simulator::from_snapshot(state));
    game.units.insert((actor, 1), id);
    let before = json!({
        "owner": 1, "id": 1, "x": c.x, "y": c.y, "damage": 0, "moves": 512,
        "attacks": 1, "fortify": 0, "embarked": 0, "activity": "6b25012e",
        "queue": 0, "front": -1,
    });
    let request = json!({
        "kind":"action","name":"unit_operation","event_index":1,"owner":1,
        "unit_key":"UNIT_ROMAN_LEGION","type_key":"UNITOPERATION_BUILD_IMPROVEMENT",
        "parameters":{"item":"IMPROVEMENT_ROMAN_FORT"},"handler":2,"before":before
    });
    let mut reply = json!({"kind":"result","action":1,"after":before});
    game.step(&request).unwrap();
    game.step(&reply).unwrap();
    assert_eq!(game.sim.state().units().get(id).unwrap().charges, 1);
    assert_eq!((game.orders, game.results), (0, 1));
    game.step(&request).unwrap();
    reply["after"]["moves"] = json!(0);
    assert!(game.step(&reply).is_err());
}
