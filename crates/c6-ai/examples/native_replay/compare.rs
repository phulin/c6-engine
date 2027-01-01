#[path = "compare/continuous.rs"]
pub mod continuous;
#[path = "compare/controller.rs"]
mod controller;
use super::{
    Frame, Result,
    import::{Sample, Snapshot, coordinate, key},
    orders, seat,
};
use crate::archive::{ArchivedEvent as Event, ArchivedKind as Kind, Recording};
use c6_core::{MovementPoints as Mp, PlayerId, UnitId};
use c6_sim::{SimRuntime, Simulator, WorldMut, state::Unit};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
struct Before {
    #[serde(flatten)]
    unit: Sample,
    max_moves: u32,
    max_attacks: u8,
}

#[derive(Deserialize)]
pub struct Call {
    event_index: u64,
    turn: u32,
    step: u32,
    pub result_index: u64,
    name: String,
    owner: u32,
    unit: u32,
    unit_key: String,
    before: Before,
    after: Option<Sample>,
    damage: Option<i16>,
    parent_action: Option<u64>,
}

#[derive(Default, Serialize)]
pub(super) struct Counts {
    compared: u64,
    divergent: u64,
    pub(super) unknown: u64,
    unsupported: u64,
    pub(super) skipped: u64,
}

#[derive(Default, Serialize)]
pub struct Report {
    seed: u64,
    intervals: u32,
    pub skipped: u32,
    counts: BTreeMap<&'static str, Counts>,
    unsupported: BTreeMap<String, u32>,
    rejected: BTreeMap<String, u32>,
    orders: BTreeMap<String, Counts>,
    research_orders: u64,
    #[serde(skip)]
    turn: u32,
    #[serde(skip)]
    step: u32,
}
impl Report {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }
    pub(super) fn count(&mut self, scope: &'static str) -> &mut Counts {
        self.counts.entry(scope).or_default()
    }
    fn diff(
        &self,
        scope: &str,
        event: u64,
        entity: &str,
        field: &str,
        expected: impl Serialize,
        actual: impl Serialize,
    ) {
        println!(
            "{}",
            json!({"seed":self.seed,"turn":self.turn,"step":self.step,"event":event,
            "conditional":matches!(scope,"commands"|"operation_start"|"controller"|"command_rng"|"routes"|"unit_save"|"research_save"|"city_save"|"governor_save"|"governor_orders"|"governor_calls"|"government_orders"|"government_save"),
            "scope":scope,"entity":entity,"field":field,"expected":expected,"actual":actual})
        );
    }
    pub(super) fn check<T: PartialEq + Serialize>(
        &mut self,
        scope: &'static str,
        event: u64,
        entity: &str,
        field: &str,
        expected: T,
        actual: T,
    ) {
        self.count(scope).compared += 1;
        if expected != actual {
            self.count(scope).divergent += 1;
            self.diff(scope, event, entity, field, expected, actual);
        }
    }
    pub fn finish(self, broken: u32) -> Result<()> {
        println!("{}", json!({"summary":self}));
        if broken > 0
            || self.intervals == 0
            || ["commands", "unit_calls", "draws", "save_fields"]
                .iter()
                .any(|s| self.counts.get(s).is_none_or(|c| c.compared == 0))
        {
            return Err("incomplete comparison".into());
        }
        if self.counts.values().any(|c| c.divergent > 0) {
            return Err("replay differences".into());
        }
        Ok(())
    }
}

type Id = (u32, u32);
fn label((owner, id): Id) -> String {
    format!("unit/{owner}/{id}")
}
pub(super) type Units = HashMap<(PlayerId, u32), UnitId>;

fn bind(w: &mut WorldMut<'_>, units: &mut Units, b: &Sample) -> Result<Option<UnitId>> {
    if b.x < 0 {
        return Ok(None);
    }
    let pos = coordinate(b.x as u32, b.y as u32)?;
    let actor = seat(b.owner);
    let id = match units
        .get(&(actor, b.id))
        .copied()
        .filter(|&id| w.state().units().get(id).is_some())
    {
        Some(id) => id,
        None => {
            let Some(id) = b.place(w)? else {
                return Ok(None);
            };
            units.insert((actor, b.id), id);
            id
        }
    };
    if w.unit(id).plot != pos {
        w.move_unit(id, pos)
    }
    w.set_unit_hp(id, 100 - b.damage);
    w.set_unit_movement(id, Mp::from_q8(b.moves));
    w.set_unit_attacks_remaining(id, b.attacks);
    w.set_unit_fortified_turns(id, b.fortify);
    w.set_unit_embarked(id, b.embarked != 0);
    Ok(Some(id))
}

const FIELDS: [&str; 6] = ["plot", "moves", "attacks", "damage", "embarked", "fortify"];
type Values = [i64; 6];
fn actual(u: Option<&Unit>) -> Values {
    match u {
        None => [-1; 6],
        Some(u) => [
            if u.plot.is_none() {
                -1
            } else {
                u.plot.index() as i64
            },
            u.movement.q8().into(),
            u.attacks_remaining.into(),
            i64::from(100 - u.hp),
            u.embarked.into(),
            u.fortified_turns.into(),
        ],
    }
}
fn expected(u: &Sample) -> Values {
    [
        if u.x < 0 {
            -1
        } else {
            i64::from(u.x + 74 * u.y)
        },
        u.moves.into(),
        u.attacks.into(),
        u.damage.into(),
        u.embarked.into(),
        u.fortify.into(),
    ]
}

// Run nested counter writes on a separate world. Their enclosing command
// already applies its own effects. Only the last writer can predict a save.
fn counters(w: &mut WorldMut<'_>, units: &mut Units, c: &Call) -> Result<Option<(usize, i64)>> {
    let Some(id) = bind(w, units, &c.before.unit)? else {
        return Ok(None);
    };
    let field = match c.name.as_str() {
        "restore_moves" => {
            w.begin_unit_turn(
                id,
                Mp::from_whole(c.before.max_moves),
                c.before.unit.attacks,
                true,
            );
            1
        }
        "restore_attacks" => {
            w.set_unit_attacks_remaining(id, c.before.max_attacks);
            2
        }
        "finish_moves" => {
            w.set_unit_movement(id, Mp::ZERO);
            1
        }
        "damage" => {
            w.damage_unit(id, c.damage.ok_or("missing damage")? - c.before.unit.damage);
            3
        }
        _ => unreachable!(),
    };
    Ok(Some((field, actual(Some(w.unit(id)))[field])))
}

/// Compare the first plan, including future turns. Never supply a native
/// waypoint to the search or use it to correct command execution.
fn route(
    report: &mut Report,
    sim: &Simulator,
    c: &Call,
    id: UnitId,
    order: &c6_sim::Command,
    path: &[[i64; 5]],
) {
    use c6_sim::{
        Command, MovementOrder as M,
        movement::{SpatialQueries, search::MovementPolicy as Policy},
    };
    let Command::Movement(order) = order else {
        return;
    };
    let state = sim.state();
    let u = state.units().get(id).unwrap();
    let (goal, policy) = match *order {
        M::AttackMove { destination, .. }
            if state
                .players()
                .get(u.owner)
                .unwrap()
                .visible
                .contains(destination.index()) =>
        {
            (destination, Policy::ATTACK)
        }
        M::SafeMove { destination, .. } => (destination, Policy::SAFE),
        M::MoveTo { destination, .. } | M::AttackMove { destination, .. } => {
            (destination, Policy::MOVE)
        }
        M::ExploreTo {
            destination,
            ignore_future_blockers,
            ..
        } => (destination, Policy::explore(false, ignore_future_blockers)),
        M::ProjectedMove {
            destination,
            known_only,
            avoid_land_danger,
            avoid_hostile,
            ..
        } => (
            destination,
            Policy::projected(known_only, avoid_land_danger, avoid_hostile),
        ),
        _ => return,
    };
    let Some((origin, steps)) = path.split_last() else {
        report.count("routes").skipped += 1;
        return;
    };
    let plot = |node: &[i64; 5]| node[0] + 74 * node[1];
    // A path copied during a later leg or an unrelated operation has
    // no matching search input at this request boundary.
    if plot(origin) != u.plot.index() as i64
        || origin[3] != i64::from(c.before.unit.moves)
        || steps.first().is_none_or(|p| plot(p) != goal.index() as i64)
    {
        report.count("routes").skipped += 1;
        return;
    }
    let mut query = SpatialQueries::new(state, u.owner);
    let got = query.ordered(id, goal, policy).unwrap_or_default();
    report.count("routes").compared += 1;
    for n in 0..steps.len().max(got.len()) {
        let want = steps.iter().rev().nth(n).map(|p| [plot(p), p[2], p[3]]);
        let found = got.get(n).map(|a| {
            [
                a.plot.index() as i64,
                1 + i64::from(a.turn),
                i64::from(a.remaining.q8()),
            ]
        });
        if want != found {
            report.count("routes").divergent += 1;
            report.diff(
                "routes",
                c.event_index,
                &label((c.owner, c.unit)),
                &format!("step/{}", n + 1),
                want,
                found,
            );
            break;
        }
    }
}

pub fn interval(
    report: &mut Report,
    left: Frame,
    snapshot: Snapshot,
    right: &Frame,
    events: Vec<crate::archive::Event>,
    mut calls: Vec<Call>,
    draws: Vec<(u64, [u32; 2], u32)>,
    routes: &HashMap<u64, Vec<[i64; 5]>>,
) -> Result<()> {
    report.step = left.step;
    report.turn = left.turn;
    let Snapshot {
        state,
        mut units,
        cities,
        ..
    } = snapshot;
    let mut scratch = state.clone();
    let mut ids = units.clone();
    let mut rng = state.rng().gameplay;
    let mut sim = Simulator::from_snapshot(state);
    let mut by_event = HashMap::new();
    for (i, c) in calls.iter_mut().enumerate() {
        if c.event_index <= left.event_index
            || c.result_index <= c.event_index
            || (c.owner, c.unit) != (c.before.unit.owner, c.before.unit.id)
            || by_event.insert(c.event_index, i).is_some()
        {
            return Err(format!("invalid unit call {}", c.event_index).into());
        }
        c.before.unit.unit_key = std::mem::take(&mut c.unit_key);
    }
    let data = Recording::interval(events)?;
    let actions = &data.events;
    let results: HashMap<_, _> = actions
        .iter()
        .enumerate()
        .filter_map(|(i, a)| match &a.kind {
            Kind::Result(o) => Some((o.action, i)),
            _ => None,
        })
        .collect();
    let mut predicted = HashMap::new();
    let mut research = BTreeSet::new();
    let mut draws = draws.into_iter().peekable();
    let mut consumed = 0;
    for i in 0..=actions.len() {
        let event = actions.get(i).map_or(right.event_index, |a| a.event_index);
        while let Some((at, old, bound)) = draws.next_if(|d| d.0 <= event) {
            report.check(
                "draws",
                at,
                "gameplay",
                "cursor",
                old,
                [rng.seed(), rng.call_count()],
            );
            rng.below(bound);
        }
        let Some(a) = actions.get(i) else { break };
        if i < consumed {
            continue;
        }
        if matches!(a.kind, Kind::Unlock) || matches!(a.kind, Kind::Review) && a.civic.is_some() {
            super::government::unlock(&mut sim, a)?;
            continue;
        }
        if let Kind::Grant { titles } = a.kind {
            let actor = seat(a.owner.ok_or("title recipient")?);
            sim.world_mut().add_governor_titles(actor, titles as u8);
            continue;
        }
        let governor = super::governors::kind(a);
        if governor.is_none()
            && !matches!(
                a.kind,
                Kind::Action(_) | Kind::Phase | Kind::Clear | Kind::Input
            )
        {
            continue;
        }
        report.turn = a.turn;
        report.step = a.step;
        let name = a.name.as_deref().ok_or("missing action name")?;
        let kind = a.type_key.as_deref().unwrap_or(name);
        if let Some(n) = a.calls.as_ref().copied().map(u64::from) {
            report.check(
                "cursors",
                event,
                "gameplay",
                "input",
                n,
                u64::from(rng.call_count()),
            );
        }
        if matches!(name, "government" | "slot_policy") {
            let raw = a.owner.ok_or("policy owner")?;
            let actor = seat(raw);
            sim.world_mut().set_turn(report.turn);
            sim.world_mut().set_active_player(actor);
            let error = controller::policy_command(sim.state(), actor, a)
                .and_then(|cmd| sim.step(actor, cmd).map_err(|e| format!("{e:?}").into()))
                .err()
                .map(|e| e.to_string());
            report.check(
                "government_orders",
                event,
                &format!("player/{raw}"),
                "rejection",
                None,
                error,
            );
            continue;
        }
        if name == "activate"
            && let Some(raw @ 0..=5) = a.owner.as_ref().copied()
        {
            sim.world_mut().advance_governors(seat(raw));
        }
        if let Some(kind) = governor {
            super::governors::request(&mut sim, report, &cities, kind, a)?;
            continue;
        }
        // A side record can share an index with the following unit call.
        let call = by_event
            .get(&event)
            .filter(|_| a.before().is_ok())
            .map(|&i| &calls[i]);
        if matches!(a.kind, Kind::Phase) {
            continue;
        }
        let choice = matches!(name, "research" | "civic" | "next_civic");
        if (call.is_none() && !choice)
            || (name == "unit_operation" && a.operation()?.append != Some(0))
        {
            report.count("commands").unsupported += 1;
            *report.unsupported.entry(kind.into()).or_default() += 1;
            continue;
        }
        let raw = a.owner.ok_or("missing player")?;
        let actor = seat(raw);
        let mut world = sim.world_mut();
        world.set_turn(report.turn);
        world.set_active_player(actor);
        world.set_gameplay_rng(rng);
        let end = results.get(&event).copied().filter(|_| call.is_some());
        let returned = end.map(|index| &actions[index]);
        let mut bound = None;
        let command = if let Some(c) = call {
            if c.owner != raw || a.unit != Some(c.unit) {
                return Err(format!("wrong unit at {event}").into());
            }
            if let Some(result) = returned {
                if result.event_index != c.result_index || end.is_some_and(|index| index <= i) {
                    return Err(format!("wrong result at {event}").into());
                }
                if let Some(after) = &c.after {
                    let Kind::Result(o) = &result.kind else {
                        unreachable!()
                    };
                    let row = o.sample()?;
                    report.check(
                        "recording",
                        event,
                        &label((raw, c.unit)),
                        "unit_result",
                        expected(after),
                        row.values(),
                    );
                }
            }
            let Some(id) = bind(&mut world, &mut units, &c.before.unit)? else {
                report.count("commands").unknown += 1;
                continue;
            };
            world.set_unit_movement_start(id, Mp::from_whole(c.before.max_moves));
            world.set_unit_has_moved(id, c.before.unit.moves < c.before.max_moves * 256);
            world.set_unit_acted(id, false);
            let command = orders::unit(&sim, &units, id, a);
            if let (Some(path), Some(order)) = (routes.get(&event), &command) {
                route(report, &sim, c, id, order, path)
            }
            bound = Some((c, id));
            command
        } else {
            research.remove(&(raw, name));
            orders::research(sim.state(), a)
        };
        let Some(cmd) = command else {
            report.count("commands").unsupported += 1;
            *report.unsupported.entry(kind.into()).or_default() += 1;
            continue;
        };
        // Only command-local reactions are driven in this diagnostic mode.
        // Phase grants come from the interval's independent observations.
        let controller = end.map(|end| {
            consumed = end + 1;
            controller::Recorded::new(data.clone(), i + 1..end)
        });
        if let Some(c) = &controller {
            sim.runtime_mut().controller = Some(c.clone());
        }
        let result = if name == "unit_operation" {
            sim.submit_operation(actor, cmd).map(|started| {
                if let Some(starts) = returned.and_then(|r| match &r.kind {
                    Kind::Result(o) => o.starts.as_deref(),
                    _ => None,
                }) {
                    report.check(
                        "operation_start",
                        event,
                        kind,
                        "started",
                        !starts.is_empty(),
                        started,
                    );
                } else {
                    report.count("operation_start").unknown += 1;
                }
            })
        } else {
            sim.step(actor, cmd)
        };
        if let Some(c) = controller {
            sim.runtime_mut().controller = None;
            report.check(
                "controller",
                event,
                kind,
                "reaction",
                None,
                c.finish_request().err().map(|e| e.to_string()),
            );
        }
        if let Err(e) = result {
            report.count("commands").unknown += 1;
            *report.rejected.entry(format!("{kind}/{e:?}")).or_default() += 1;
            continue;
        }
        if choice {
            report.research_orders += 1;
            research.insert((raw, name));
            continue;
        }
        let (c, id) = bound.unwrap();
        let values = actual(sim.state().units().get(id));
        predicted.insert(event, values);
        let Some(after) = &c.after else {
            report.count("commands").unknown += 1;
            continue;
        };
        let entity = label((raw, c.unit));
        let mut bad = false;
        for (i, v) in expected(after).into_iter().enumerate() {
            if i > 0 && (values[0] < 0 || after.x < 0) {
                break;
            }
            if values[i] != v {
                report.diff("commands", event, &entity, FIELDS[i], v, values[i]);
                bad = true;
            }
        }
        let order = report.orders.entry(kind.into()).or_default();
        order.compared += 1;
        order.divergent += u64::from(bad);
        report.count("commands").compared += 1;
        report.count("commands").divergent += u64::from(bad);
        if let Some(n) = returned.and_then(|r| r.calls.as_ref().copied().map(u64::from)) {
            report.check(
                "command_rng",
                event,
                &entity,
                "calls",
                n,
                u64::from(sim.state().rng().gameplay.call_count()),
            );
        }
    }
    report.turn = right.turn;
    report.step = right.step;
    report.check(
        "save_fields",
        right.event_index,
        "gameplay",
        "cursor",
        right.random,
        [rng.seed(), rng.call_count()],
    );
    check_units(report, right, calls, &predicted, &mut scratch, &mut ids)?;
    check_research(report, right, &sim, research);
    check_cities(report, right, &sim, &cities);
    super::government::check(&sim, report, right)?;
    super::governors::check(&sim, report, &cities, right)?;
    report.intervals += 1;
    Ok(())
}

fn check_units(
    report: &mut Report,
    right: &Frame,
    calls: Vec<Call>,
    predicted: &HashMap<u64, Values>,
    scratch: &mut c6_sim::state::GameState,
    ids: &mut Units,
) -> Result<()> {
    let mut runtime = SimRuntime::setup();
    let mut w = scratch.world_mut(&mut runtime);
    let mut pending: BTreeMap<Id, [Option<i64>; 6]> = BTreeMap::new();
    for c in calls {
        report.turn = c.turn;
        report.step = c.step;
        let id = (c.owner, c.unit);
        let entry = pending.entry(id).or_default();
        if matches!(
            c.name.as_str(),
            "restore_moves" | "restore_attacks" | "damage" | "finish_moves"
        ) {
            if let (Some((i, value)), Some(after)) = (counters(&mut w, ids, &c)?, &c.after) {
                report.check(
                    "unit_calls",
                    c.event_index,
                    &label(id),
                    FIELDS[i],
                    expected(after)[i],
                    value,
                );
                entry[i] = Some(value);
            } else {
                report.count("unit_calls").unknown += 1;
                *entry = [None; 6];
            }
        } else if let Some(values) = predicted.get(&c.event_index) {
            *entry = values.map(Some);
            report.count("unit_calls").skipped += 1;
        } else if c.parent_action.is_some() {
            report.count("unit_calls").skipped += 1;
        } else {
            *entry = [None; 6];
            report.count("unit_calls").unsupported += 1;
        }
    }
    report.turn = right.turn;
    report.step = right.step;
    let event = right.event_index;
    let next: HashMap<_, _> = right
        .units
        .iter()
        .map(|u| ((u.owner, u.id), expected(u)))
        .collect();
    for (id, fields) in pending {
        let values = next.get(&id);
        for (i, val) in fields.into_iter().enumerate() {
            if let Some(val) = val
                && (i == 0 || (values.is_some() && fields[0] != Some(-1)))
            {
                report.check(
                    "unit_save",
                    event,
                    &label(id),
                    FIELDS[i],
                    values.map_or(-1, |v| v[i]),
                    val,
                );
            } else {
                report.count("unit_save").unknown += 1;
            }
        }
    }
    Ok(())
}

fn check_research(
    report: &mut Report,
    right: &Frame,
    sim: &Simulator,
    research: BTreeSet<(u32, &str)>,
) {
    let event = right.event_index;
    for (raw, name) in research {
        let p = sim.state().players().get(seat(raw)).unwrap();
        let (account, queue) = if name == "research" {
            (
                &right.tech,
                p.tech_queue()
                    .map(|k| sim.rules().tech(k).key.as_str())
                    .collect::<Vec<_>>(),
            )
        } else {
            (
                &right.civic,
                p.civic_queue()
                    .map(|k| sim.rules().civic(k).key.as_str())
                    .collect::<Vec<_>>(),
            )
        };
        let seat_index = if raw < 15 { raw } else { raw - 47 };
        if let Some(q) = &account[seat_index as usize].queue {
            let want = q
                .iter()
                .map(|s| key(s).to_ascii_lowercase())
                .collect::<Vec<_>>();
            let got = queue
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect::<Vec<_>>();
            report.check(
                "research_save",
                event,
                &format!("player/{raw}"),
                name,
                want,
                got,
            );
        } else {
            report.count("research_save").unknown += 1;
        }
    }
}

fn check_cities(
    report: &mut Report,
    right: &Frame,
    sim: &Simulator,
    cities: &HashMap<(PlayerId, u32), c6_core::CityId>,
) {
    let event = right.event_index;
    // New cities have no local handle at the left boundary. Their
    // immutable center identifies the founding site across namespaces.
    let mut sites: BTreeMap<_, _> = sim
        .state()
        .cities()
        .iter()
        .map(|(_, c)| (c.plot.index() as u32, c))
        .collect();
    for &(x, y, owner, pop, native, _, _, _) in &right.cities {
        let plot = x + 74 * y;
        let entity = format!("city/{owner}/{native}");
        let site = sites.remove(&plot);
        let Some(city) = cities
            .get(&(seat(owner), native))
            .and_then(|&id| sim.state().cities().get(id))
            .or(site)
        else {
            report.check("city_save", event, &entity, "present", true, false);
            continue;
        };
        report.check(
            "city_save",
            event,
            &entity,
            "owner",
            seat(owner).index(),
            city.owner.index(),
        );
        report.check(
            "city_save",
            event,
            &entity,
            "plot",
            x + 74 * y,
            city.plot.index() as u32,
        );
        report.check(
            "city_save",
            event,
            &entity,
            "population",
            pop,
            city.population,
        );
    }
    for plot in sites.keys() {
        report.check(
            "city_save",
            event,
            &format!("city/plot/{plot}"),
            "present",
            false,
            true,
        );
    }
}
