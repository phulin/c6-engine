//! Compare changes made by a native call, not unchanged fields copied from its input.
//! The log is in return order. Nested calls have their own comparisons.
use super::{
    import::{Frame, Snapshot},
    seat,
};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_sim::{
    Command, MovementOrder, Simulator, movement,
    state::{StandingOrder, Unit},
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize)]
pub struct Request {
    pub event_index: u64,
    pub name: String,
    owner: u32,
    key: Option<String>,
}

#[derive(Deserialize)]
pub struct Action {
    pub event_index: u64,
    pub result_index: u64,
    turn: u32,
    owner: u32,
    unit: u32,
    pub name: String,
    type_key: Option<String>,
    unit_key: String,
    damage: Option<i16>,
    before: Record,
    after: Option<Record>,
}

#[derive(Deserialize)]
struct Record {
    owner: u32,
    id: u32,
    x: i32,
    y: i32,
    moves: u32,
    damage: i16,
    attacks: u8,
    fortify: u8,
    embarked: u8,
    activity: String,
    queue: i32,
    front: i32,
    max_moves: i32,
    max_attacks: i32,
}

#[derive(Debug, Default)]
pub struct Counts {
    pub compared: usize,
    pub failed: usize,
    pub unknown: usize,
    pub unsupported: usize,
    pub skipped: usize,
}
impl Counts {
    pub fn total(&self) -> usize {
        self.compared + self.failed + self.unknown + self.unsupported + self.skipped
    }
}

#[derive(Default)]
pub struct Audit {
    pub requests: BTreeMap<String, Counts>,
    pub actions: BTreeMap<String, Counts>,
    pub boundaries: Counts,
    pub intervals: usize,
    pub uncovered: usize,
}

#[derive(Clone, Copy, Default)]
struct Touched {
    hp: Option<u64>,
    moves: Option<u64>,
    attacks: Option<u64>,
    fortify: Option<u64>,
}

pub struct Interval {
    sim: Simulator,
    research: HashMap<PlayerId, u64>,
    units: HashMap<(PlayerId, u32), UnitId>,
    touched: HashMap<UnitId, Touched>,
}

impl Interval {
    pub fn new(s: Snapshot) -> Self {
        Self {
            sim: Simulator::from_snapshot(s.state),
            research: HashMap::new(),
            units: s.units,
            touched: HashMap::new(),
        }
    }

    pub fn request(&mut self, r: &Request, audit: &mut Audit) {
        let counts = audit.requests.entry(r.name.clone()).or_default();
        if !matches!(r.owner, 0..=14 | 62 | 63) {
            counts.unknown += 1;
            return;
        }
        let actor = seat(r.owner);
        match r.name.as_str() {
            "activate" => {
                // The log gives the controller, not its intervening yields.
                let mut w = self.sim.world_mut();
                w.set_active_player(actor);
                w.set_phase(c6_sim::state::Phase::Decisions);
                counts.unknown += 1;
            }
            "deactivate" => {
                self.sim.world_mut().set_active_player(actor);
                self.sim.finish_orders();
                // Incomplete diplomacy prevents scoring contact results.
                counts.unknown += 1;
            }
            // CivicProgressChanged can also mean an inspiration or a
            // village reward. The recording doesn't identify the source.
            "civic" => counts.unknown += 1,
            "research" => {
                if self.research.remove(&actor).is_some() {
                    counts.unknown += 1;
                }
                let Some(tech) = r.key.as_deref().and_then(|key| {
                    self.sim
                        .rules()
                        .techs
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(super::import::key(key)))
                }) else {
                    counts.unsupported += 1;
                    return;
                };
                let cmd =
                    Command::Progression(c6_sim::ProgressionOrder::ChooseTech { tech: tech.kind });
                if self.sim.execute(actor, cmd).is_ok() {
                    self.research.insert(actor, r.event_index);
                } else {
                    counts.unknown += 1;
                }
            }
            _ => counts.unsupported += 1,
        }
    }

    pub fn apply(&mut self, a: &Action, audit: &mut Audit) {
        let count = audit
            .actions
            .entry(a.type_key.as_deref().unwrap_or(&a.name).to_owned())
            .or_default();
        let b = &a.before;
        let seed = self.sim.state().seed();
        if (b.owner, b.id) != (a.owner, a.unit)
            || !matches!(a.owner, 0..=14 | 62 | 63)
            || a.after
                .as_ref()
                .is_some_and(|v| (v.owner, v.id) != (a.owner, a.unit))
        {
            eprintln!(
                "seed {seed} turn {} event {} unit {}/{} identity",
                a.turn, a.event_index, a.owner, a.unit
            );
            count.failed += 1;
            return;
        }
        let actor = seat(a.owner);
        let Some(&id) = self.units.get(&(actor, a.unit)) else {
            // Produced, captured or replaced after this save.
            count.unknown += 1;
            return;
        };
        let u = self.sim.state().units().get(id).unwrap();
        let touch = self.touched.entry(id).or_default();
        let origin = self.sim.state().board().geometry().coord(u.plot);
        let same = (i32::from(origin.x), i32::from(origin.y)) == (b.x, b.y);
        if !same || b.queue != 0 {
            touch.moves = None;
        }
        if !self
            .sim
            .rules()
            .unit(u.kind)
            .key
            .eq_ignore_ascii_case(a.unit_key.trim_start_matches("UNIT_"))
        {
            *touch = Touched::default();
            count.unknown += 1;
            return;
        }
        // Never bridge a gap in the recorded history. The next call is still
        // independently checkable from its own before image.
        if 100 - u.hp != b.damage {
            touch.hp = None;
        }
        if u.movement.q8() != b.moves {
            touch.moves = None;
        }
        if u.attacks_remaining != b.attacks {
            touch.attacks = None;
        }
        if u.fortified_turns != b.fortify {
            touch.fortify = None;
        }
        let Some(after) = &a.after else {
            *touch = Touched::default();
            count.unsupported += 1;
            return;
        };
        let mut changed = Touched::default();
        let event = Some(a.event_index);
        let mut order = false;
        match a.name.as_str() {
            "damage" => {
                let Some(amount) = a.damage else {
                    count.unknown += 1;
                    return;
                };
                self.sim.world_mut().edit_unit(id, |u| {
                    u.hp = Unit::MAX_HP - b.damage;
                    // The hook records SetDamage, including negative targets
                    // when recovery overshoots full HP, not a second hit.
                    u.change_damage(amount.min(Unit::MAX_HP) - b.damage);
                });
                changed.hp = event;
            }
            "finish_moves" => {
                let mut w = self.sim.world_mut();
                w.edit_unit(id, |u| u.movement = MovementPoints::from_q8(b.moves));
                movement::finish_unit_moves(&mut w, id);
                changed.moves = event;
            }
            "restore_moves" | "restore_attacks" => {
                // The allowance is an input. This checks only the setter.
                let movement = a.name == "restore_moves";
                let limit = if movement { b.max_moves } else { b.max_attacks };
                if !(0..=255).contains(&limit) {
                    count.unknown += 1;
                    return;
                }
                if movement {
                    self.sim.world_mut().edit_unit(id, |u| {
                        u.restore_movement(MovementPoints::from_whole(limit as u32))
                    });
                    changed.moves = event;
                } else {
                    self.sim
                        .world_mut()
                        .edit_unit(id, |u| u.attacks_remaining = limit as u8);
                    changed.attacks = event;
                }
            }
            "unit_operation"
                if matches!(
                    a.type_key.as_deref(),
                    Some("UNITOPERATION_SKIP_TURN" | "UNITOPERATION_FORTIFY")
                ) =>
            {
                if b.queue != 0
                    || b.activity != "6b25012e"
                    || b.embarked != 0
                    || !same
                    || b.damage >= 100
                {
                    count.unknown += 1;
                    *touch = Touched::default();
                    return;
                }
                let mut w = self.sim.world_mut();
                w.set_active_player(actor);
                w.edit_unit(id, |u| {
                    u.movement = MovementPoints::from_q8(b.moves);
                    u.hp = 100 - b.damage;
                    u.fortified_turns = b.fortify;
                    u.standing_order = StandingOrder::None;
                });
                let cmd = if a.type_key.as_deref() == Some("UNITOPERATION_SKIP_TURN") {
                    MovementOrder::SkipUnit { unit: id }
                } else {
                    let u = self.sim.state().units().get(id).unwrap();
                    if movement::individual_movement(self.sim.rules(), self.sim.state(), u).q8()
                        as i32
                        != b.max_moves * 256
                    {
                        count.unknown += 1;
                        return;
                    }
                    changed.fortify = event;
                    MovementOrder::FortifyUnit { unit: id }
                };
                if self.sim.execute(actor, Command::Movement(cmd)).is_err() {
                    count.unknown += 1;
                    return;
                }
                order = true;
            }
            _ => {
                count.unsupported += 1;
                *touch = Touched::default();
                return;
            }
        }
        let u = self.sim.state().units().get(id).unwrap();
        let mut failed = false;
        macro_rules! check {
            ($field:ident,$actual:expr) => {
                if $actual != after.$field {
                    failed = true;
                    eprintln!(
                        "seed {seed} turn {} action {} {} unit {}/{} {} expected {:?} got {:?}",
                        a.turn,
                        a.event_index,
                        a.name,
                        a.owner,
                        a.unit,
                        stringify!($field),
                        after.$field,
                        $actual
                    );
                }
            };
        }
        if changed.hp.is_some() {
            check!(damage, 100 - u.hp);
            touch.hp = event;
        }
        if changed.moves.is_some() {
            check!(moves, u.movement.q8());
            // An outstanding route can spend points without a separate
            // recorded request. Its destination isn't in the unit prefix.
            touch.moves = if b.queue == 0 && same { event } else { None };
        }
        if changed.attacks.is_some() {
            check!(attacks, u.attacks_remaining);
            touch.attacks = event;
        }
        if changed.fortify.is_some() {
            check!(fortify, u.fortified_turns);
            touch.fortify = event;
        }
        if order {
            let activity = match u.standing_order {
                StandingOrder::Skip | StandingOrder::HeldFortify => "047c048b",
                StandingOrder::Fortify if u.has_pending_operation() => "490cc8e1",
                StandingOrder::Fortify => "d0aed661",
                other => {
                    eprintln!("unsupported activity {other:?}");
                    "unexpected"
                }
            };
            check!(activity, activity);
            check!(queue, i32::from(u.has_pending_operation()));
            check!(front, if u.has_pending_operation() { 12 } else { -1 });
        }
        if failed {
            count.failed += 1;
        } else {
            count.compared += 1;
        }
    }

    pub fn compare(self, next: &Frame, audit: &mut Audit) {
        let mut checks = 0;
        let state = self.sim.state();
        for (actor, event) in self.research {
            let counts = audit.requests.get_mut("research").unwrap();
            let player = state.players().get(actor).unwrap();
            let (Some(queue), Some(tech)) =
                (&next.tech[account_index(actor)].queue, player.current_tech)
            else {
                counts.unknown += 1;
                continue;
            };
            let key = &self.sim.rules().tech(tech).key;
            if queue
                .first()
                .is_some_and(|k| key.eq_ignore_ascii_case(super::import::key(k)))
            {
                counts.compared += 1;
            } else {
                counts.failed += 1;
                eprintln!(
                    "seed {} turn {} save {} after action {event} player {actor:?} research expected {queue:?} got {key}",
                    state.seed(),
                    next.turn,
                    next.event_index
                );
            }
        }
        for b in &next.units {
            if b.x < 0 {
                audit.boundaries.skipped += 4;
                continue;
            }
            let Some(id) = self.units.get(&(seat(b.owner), b.id)) else {
                audit.boundaries.unknown += 4;
                continue;
            };
            let Some(t) = self.touched.get(id) else {
                audit.boundaries.unknown += 4;
                continue;
            };
            let Some(u) = state.units().get(*id) else {
                audit.boundaries.unknown += 4;
                continue;
            };
            macro_rules! compare {
                ($event:expr,$field:ident,$value:expr)=>{
                    if let Some(event)=$event{
                        checks+=1;
                        if b.$field!=$value{
                            audit.boundaries.failed+=1;
                            eprintln!("seed {} turn {} save {} after action {event} unit {}/{} {} expected {} got {}",state.seed(),next.turn,next.event_index,b.owner,b.id,stringify!($field),b.$field,$value);
                        }else{audit.boundaries.compared+=1;}
                    }else{audit.boundaries.unknown+=1;}
                }
            }
            compare!(t.hp, damage, 100 - u.hp);
            compare!(t.attacks, attacks, u.attacks_remaining);
            compare!(t.moves, moves, u.movement.q8());
            compare!(t.fortify, fortify, u.fortified_turns);
        }
        audit.intervals += 1;
        audit.uncovered += usize::from(checks == 0);
    }
}

fn account_index(actor: PlayerId) -> usize {
    match actor.index() {
        15 => 16,
        16 => 15,
        k => k,
    }
}
