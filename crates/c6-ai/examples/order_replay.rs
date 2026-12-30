//! Replay the bounded native Duel using recorded major orders and live NPCs.
use c6_ai::NpcDriver;
use c6_core::{
    BuildingKind, CivicKind, GovernmentKind, PlayerId, PlotId, PolicyKind, TechKind, UnitId,
    UnitKind,
};
use c6_rules::{Difficulty, Leader, PolicySlotKind};
use c6_sim::state::{PlayerKind, PolicyPlacement, PolicyPosition, ProductionItem};
use c6_sim::{
    CityOrder, Command, MatchConfig, MovementOrder, ProgressionOrder, SeatDifficulty, Simulator,
    StockSetup, UnitOrder,
};
use c6_view::PlayerView;

fn duel() -> Simulator {
    Simulator::new_stock_with_setup(
        MatchConfig::default(),
        StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            difficulty: Difficulty::Prince,
            seats: &[SeatDifficulty {
                human: true,
                difficulty: Some(Difficulty::Prince),
            }; 2],
            ..Default::default()
        },
    )
    .unwrap()
}
#[path = "order_replay/audit.rs"]
mod audit;
#[path = "order_replay/builds.rs"]
mod builds;
#[path = "order_replay/camps.rs"]
mod camps;
#[path = "order_replay/capture.rs"]
mod capture;
#[path = "order_replay/combat.rs"]
mod combat;
use capture::{Capture, Order};
use serde_json::json;

fn xy(sim: &Simulator, plot: PlotId) -> [i32; 2] {
    let c = sim.state().board().geometry().coord(plot);
    [i32::from(c.x), i32::from(c.y)]
}

fn frame(sim: &Simulator) {
    let id = sim.state().active_player();
    write_frame(sim, id, "C6_FRAME");
    research_frame(sim, "start");
    if id == PlayerId::new(0) {
        camps::report(sim);
        builds::round(sim);
    }
}

fn before_activation(sim: &Simulator) {
    research_frame(sim, "end");
    let next = (sim.state().active_player().index() + 1) % 5;
    if next < 4 {
        write_frame(sim, PlayerId::new(next as u32), "C6_BEFORE");
    }
}

/// Bracket active orders so a boost during movement is dated to this turn,
/// even if it would first be visible at the next activation.
fn research_frame(sim: &Simulator, phase: &str) {
    let s = sim.state();
    let id = s.active_player();
    if id.index() >= 4 || std::env::var_os("C6_AUDIT_RESEARCH").is_none() {
        return;
    }
    let p = s.players().get(id).unwrap();
    let mut completed = vec![];
    let mut boosted = vec![];
    let mut progress = serde_json::Map::new();
    let mut record = |key: String, known: bool, boost: bool, value: i64| {
        if known {
            completed.push(key.clone());
        }
        if boost {
            boosted.push(key.clone());
        }
        if value != 0 {
            progress.insert(key, value.into());
        }
    };
    for (i, def) in sim.rules().techs.iter().enumerate() {
        record(
            format!("TECH_{}", def.key.to_ascii_uppercase()),
            p.techs.contains(i),
            p.tech_boosts.contains(i),
            p.tech_progress_precise(i),
        );
    }
    for (i, def) in sim.rules().civics.iter().enumerate() {
        record(
            format!("CIVIC_{}", def.key.to_ascii_uppercase()),
            p.civics.contains(i),
            p.civic_boosts.contains(i),
            p.civic_progress_precise(i),
        );
    }
    println!(
        "C6_RESEARCH {}",
        json!({"turn":s.turn(),"owner":id,"phase":phase,
        "completed":completed,"boosted":boosted,"progress":progress})
    );
}

fn write_frame(sim: &Simulator, id: PlayerId, tag: &str) {
    let s = sim.state();

    let v = PlayerView::from_simulator(sim, id).unwrap();
    let p = v.player();
    let units = p
        .units
        .iter()
        .map(|&id| {
            let u = s.units().get(id).unwrap();
            json!([
                id,
                sim.rules().units[u.kind.index()].name,
                xy(sim, u.plot),
                u.movement
            ])
        })
        .collect::<Vec<_>>();
    let cities=p.cities.iter().map(|&id|{
let c=s.cities().get(id).unwrap();
json!({"id":id,"xy":xy(sim,c.plot),"population":c.population,"queue":c.queue,"yields":v.city_yields(id),"food":c.food_stored})
}).collect::<Vec<_>>();
    let i = v.income_and_production().0;
    let owned = (0..s.board().plot_count())
        .map(|i| PlotId::new(i as u32))
        .filter(|&plot| s.board().owner(plot) == Some(id))
        .count();
    println!(
        "{tag} {}",
        json!({"owned":owned,"turn":s.turn(),"owner":id,"units":units,"cities":cities,"gold100":p.gold,"faith100":p.faith,"techs":p.techs.count(),"civics":p.civics.count(),"research":p.current_tech,"civic":p.current_civic,"tech_boosts":p.tech_boosts,"income_q8":[i.science,i.culture,i.gold,i.faith],"draws":s.rng().gameplay.call_count()})
    );
}

fn named<'a>(
    names: impl Iterator<Item = &'a String>,
    prefix: &str,
    key: &str,
) -> Result<u16, String> {
    let mut matches = names
        .enumerate()
        .filter(|(_, name)| format!("{prefix}{}", name.to_ascii_uppercase()) == key);
    match (matches.next(), matches.next()) {
        (Some((i, _)), None) => Ok(i as u16),
        _ => Err(format!("unmapped or ambiguous stock key {key}")),
    }
}

// Native IDs use a one-based creation serial and a reusable owner slot.
// Track creations independently from the orders, including retired settlers.
#[derive(Default)]
struct Roster(Vec<UnitId>);
impl Roster {
    fn refresh(&mut self, live: &[UnitId]) {
        for &unit in live {
            if !self.0.contains(&unit) {
                self.0.push(unit);
            }
        }
    }
    fn lookup(&self, p: &c6_sim::state::Player, actor: i64) -> Option<UnitId> {
        let id = u32::try_from(actor).ok()?;
        let serial = (id >> 16) as usize;
        let slot = (id & 0xffff) as usize;
        let unit = *self.0.get(serial.checked_sub(1)?)?;
        (p.next_unit_instance(slot) == Some((slot, c6_sim::state::UnitInstance::Unit(unit))))
            .then_some(unit)
    }
}

fn command(sim: &Simulator, units: &Roster, o: &Order) -> Result<Command, String> {
    let s = sim.state();
    let r = sim.rules();
    let p = s.players().get(s.active_player()).unwrap();
    let target = || {
        s.board()
            .geometry()
            .plot_at(o.target[0].try_into().ok()?, o.target[1].try_into().ok()?)
    };
    let unsupported = || format!("unsupported order {o:?}");
    match o.kind.as_str() {
        "unit" => {
            let unit = units.lookup(p, o.actor).ok_or_else(unsupported)?;
            let u = s
                .units()
                .get(unit)
                .ok_or_else(|| format!("missing {unit:?}"))?;
            let origin = xy(sim, u.plot);
            if origin != o.origin || !p.units.contains(&unit) {
                return Err(format!(
                    "expected {:?}, simulator {unit:?} at {origin:?}",
                    o.origin
                ));
            }
            match o.name.as_str() {
                "found_city" => Ok(Command::Unit(UnitOrder::FoundCity {
                    settler: unit,
                    name: p.name.clone(),
                })),
                "move" => Ok(Command::Movement(MovementOrder::MoveTo {
                    unit,
                    destination: target().ok_or_else(unsupported)?,
                })),
                "skip" => Ok(Command::Movement(MovementOrder::SkipUnit { unit })),
                "fortify" => Ok(Command::Movement(MovementOrder::FortifyUnit { unit })),
                _ => Err(unsupported()),
            }
        }
        "production" => {
            let city = p
                .cities
                .iter()
                .copied()
                .find(|&id| Some(s.cities().get(id).unwrap().plot) == target())
                .ok_or_else(unsupported)?;
            let item = if o.name.starts_with("UNIT_") {
                ProductionItem::Unit(UnitKind::new(named(
                    r.units.iter().map(|d| &d.key),
                    "UNIT_",
                    &o.name,
                )?))
            } else {
                ProductionItem::Building(BuildingKind::new(named(
                    r.buildings.iter().map(|d| &d.key),
                    "BUILDING_",
                    &o.name,
                )?))
            };
            Ok(Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }))
        }
        "research" => Ok(Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::new(named(r.techs.iter().map(|d| &d.key), "TECH_", &o.name)?),
        })),
        "civic" => Ok(Command::Progression(ProgressionOrder::ChooseCivic {
            civic: CivicKind::new(named(r.civics.iter().map(|d| &d.key), "CIVIC_", &o.name)?),
        })),
        "government" if o.actor == -1 => {
            Ok(Command::Progression(ProgressionOrder::SetGovernment {
                government: GovernmentKind::new(named(
                    r.governments.iter().map(|d| &d.key),
                    "GOVERNMENT_",
                    &o.name,
                )?),
            }))
        }
        "policy" => {
            let view = PlayerView::from_simulator(sim, p.id).ok_or_else(unsupported)?;
            // Culture::BuildSlots appends government rows in definition order.
            // Modified slots are appended or removed separately, so counts alone
            // cannot identify their native order.
            if p.government.is_none() {
                return Err(unsupported());
            }
            let gov = r.government(p.government);
            let counts = [
                gov.military_slots,
                gov.economic_slots,
                gov.diplomatic_slots,
                gov.wildcard_slots,
            ];
            if view.policy_slots() != counts {
                return Err(unsupported());
            }
            use PolicySlotKind::{Diplomatic, Economic, Military, Wildcard};
            let position = [Military, Economic, Diplomatic, Wildcard]
                .into_iter()
                .zip(counts)
                .flat_map(|(slot, n)| (0..n).map(move |index| PolicyPosition { slot, index }))
                .nth(o.actor.try_into().map_err(|_| unsupported())?)
                .ok_or_else(unsupported)?;
            let policy = PolicyKind::new(named(
                r.policies.iter().map(|d| &d.key),
                "POLICY_",
                &o.name,
            )?);
            let mut placements =
                c6_sim::progression::government::placements(sim.rules(), sim.state(), p);
            if placements.iter().any(|card| card.position == position) {
                return Err(unsupported());
            }
            placements.push(PolicyPlacement { position, policy });
            Ok(Command::Progression(ProgressionOrder::SetPolicySlots {
                placements,
            }))
        }
        "end_turn" if o.name == "end_turn" => Ok(Command::EndTurn),
        _ => Err(unsupported()),
    }
}

fn major_counts(sim: &Simulator) -> (usize, usize) {
    let state = sim.state();
    let spy = Some(UnitKind::Spy);
    state
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .fold((0, 0), |(units, cities), (_, p)| {
            // Arena samples PlayerUnits::GetSize. The treasury scan visits
            // every occupied slot, including delayed deaths until DoEndTurn.
            (
                units + p.disband_candidates(state, spy).count(),
                cities + p.cities.len(),
            )
        })
}

#[derive(Default)]
struct Report {
    major: usize,
    npc: usize,
    first: Option<String>,
}

impl Report {
    fn checkpoint(&mut self, c: &Capture, sim: &Simulator, index: usize, label: &str) {
        let actual = sim.state().rng().gameplay;
        let expected = c.stream[index];
        if actual != expected {
            let diff = format!("{label} native={expected:?} sim={actual:?}");
            println!("RNG divergence {diff}");
            self.first.get_or_insert(diff);
        }
    }

    fn play(&mut self, c: &Capture, rounds: bool) -> Result<(), String> {
        let mut sim = duel();
        let mut rosters = [Roster::default(), Roster::default()];
        let mut npc = NpcDriver::new();
        audit::report(&sim, "before");
        frame(&sim);
        for (seq, o) in c.orders.iter().enumerate() {
            let actor = sim.state().active_player();
            println!("major seq={seq} {o:?}");
            if actor != PlayerId::new(o.owner) || sim.state().turn() as usize != o.half / 2 + 1 {
                return Err(format!(
                    "unexpected turn {} actor {actor:?}",
                    sim.state().turn()
                ));
            }
            self.checkpoint(c, &sim, o.before, &format!("before seq={seq}"));
            let units = &mut rosters[actor.index()];
            units.refresh(&sim.state().players().get(actor).unwrap().units);
            let cmd = command(&sim, units, o)?;
            let v = PlayerView::from_simulator(&sim, actor).unwrap();
            npc.observe_major(&v);
            let end = cmd == Command::EndTurn;
            if end {
                before_activation(&sim);
                npc.finish_major(&v);
            }
            let moved = match cmd {
                Command::Movement(MovementOrder::MoveTo { unit, .. }) => Some(unit),
                _ => None,
            };
            println!("  {cmd:?} native draws {:?}", &c.draws[o.before..o.after]);
            let exchange = combat::Exchange::before(&sim, &cmd);
            let result = sim
                .trace_decision(actor, cmd)
                .map_err(|e| format!("rejected {e:?}, obligations {:?}", sim.obligations(actor)))?;
            exchange.after(&result);
            builds::credits(&sim, &result);
            self.major += 1;
            if let Some(unit) = moved {
                let pos = sim.state().units().get(unit).map(|u| xy(&sim, u.plot));
                if pos != Some(o.actual) {
                    return Err(format!("move expected {:?} got {pos:?}", o.actual));
                }
            }
            if !end {
                self.checkpoint(c, &sim, o.after, &format!("after seq={seq}"));
                continue;
            }
            // Compare EndTurn only after returning control to a major.
            let mut steps = 0;
            let mut last = None;
            loop {
                let actor = sim.state().active_player();
                let kind = sim.state().players().get(actor).unwrap().kind;
                if kind == PlayerKind::Major {
                    break;
                }
                if steps == 512 {
                    return Err(format!("NPC stalled {actor:?}"));
                }
                steps += 1;
                if last != Some(actor) {
                    frame(&sim);
                    last = Some(actor);
                }
                let mut draws = Vec::new();
                let d = npc.decide_with_log(&sim, Some(&mut draws));
                println!(
                    "npc {} {actor:?} {:?} rng={} decision draws {:?}",
                    self.npc,
                    d.command(),
                    sim.state().rng().gameplay.call_count(),
                    draws
                );
                if d.command() == &Command::EndTurn {
                    before_activation(&sim);
                }
                let exchange = combat::Exchange::before(&sim, d.command());
                let result = sim
                    .trace_decision(actor, d)
                    .map_err(|e| format!("NPC rejected {e:?}"))?;
                exchange.after(&result);
                builds::credits(&sim, &result);
                self.npc += 1;
            }
            let boundary = c.boundaries[o.half];
            let counts = major_counts(&sim);
            if counts != c.counts[o.half] {
                return Err(format!(
                    "half={} major units/cities native={:?} sim={counts:?}",
                    o.half, c.counts[o.half]
                ));
            }
            println!(
                "half={} native draws {:?} simulator {:?}",
                o.half,
                &c.draws[o.before..boundary],
                sim.state().rng().gameplay
            );
            self.checkpoint(
                c,
                &sim,
                boundary,
                &format!("half={} after seq={seq}", o.half),
            );
            // The arena snapshots after both halves and NPC upkeep, when
            // seat zero has already entered its next activation.
            if rounds && o.half % 2 == 1 {
                let round = o.half / 2 + 1;
                if sim.state().active_player() != PlayerId::new(0)
                    || sim.state().turn() as usize != round + 1
                {
                    return Err(format!("unexpected boundary after round {round}"));
                }
                audit::report(&sim, &format!("round {round}"));
            }
            frame(&sim);
        }
        audit::report(&sim, "after");
        Ok(())
    }
}
fn main() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1);
    let c = capture::read(args.next().expect("path to runtime.json"));
    let rounds = args.next().is_some_and(|arg| arg == "--audit-rounds");
    if rounds {
        if args.len() + 1 != c.boundaries.len() / 2 {
            eprintln!("expected a control for every preceding round");
            return std::process::ExitCode::FAILURE;
        }
        for (i, path) in args.enumerate() {
            if let Err(error) = c.check_prefix(&capture::read(path), i + 1) {
                eprintln!("{error}");
                return std::process::ExitCode::FAILURE;
            }
        }
    }
    let mut report = Report::default();
    let result = report.play(&c, rounds);
    println!(
        "executed major={}/{} npc={}",
        report.major,
        c.orders.len(),
        report.npc
    );
    if let Some(first) = &report.first {
        println!("first RNG divergence {first}");
    }
    if let Err(e) = &result {
        println!("command divergence after {} commands {e}", report.major);
    }
    if report.first.is_some() || result.is_err() {
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capital_founders_count_until_the_round_sweep_but_cannot_act() {
        let mut sim = duel();
        let mut npc = NpcDriver::new();
        let opening = [
            (TechKind::Pottery, UnitKind::Scout, (37, 16)),
            (TechKind::AnimalHusbandry, UnitKind::Warrior, (9, 10)),
        ];
        assert_eq!(major_counts(&sim), (4, 0));
        for (i, (tech, production, (x, y))) in opening.into_iter().enumerate() {
            let actor = PlayerId::new(i as u32);
            let p = sim.state().players().get(actor).unwrap();
            let settler = p.units[0];
            let unit = p.units[1];
            let name = p.name.clone();
            let destination = sim.state().board().geometry().plot_at(x, y).unwrap();
            sim.execute(
                actor,
                Command::Progression(ProgressionOrder::ChooseTech { tech }),
            )
            .unwrap();
            sim.execute(actor, Command::Unit(UnitOrder::FoundCity { settler, name }))
                .unwrap();
            let p = sim.state().players().get(actor).unwrap();
            assert_eq!(p.units, [unit]);
            assert!(sim.state().units().get(settler).is_none());
            assert_eq!(major_counts(&sim), (4, i + 1));
            let city = p.cities[0];
            sim.execute(
                actor,
                Command::City(CityOrder::Produce {
                    append: false,
                    city,
                    item: ProductionItem::Unit(production),
                }),
            )
            .unwrap();
            sim.execute(
                actor,
                Command::Movement(MovementOrder::MoveTo { unit, destination }),
            )
            .unwrap();
            sim.execute(actor, Command::EndTurn).unwrap();
            if i == 0 {
                assert_eq!(major_counts(&sim), (4, 1));
            }
        }
        while sim.state().active_player() != PlayerId::new(0) {
            let decision = npc.decide(&sim);
            sim.execute_decision(sim.state().active_player(), decision)
                .unwrap();
        }
        assert_eq!(major_counts(&sim), (2, 2));
    }

    #[test]
    fn hotseat_opens_at_native_checkpoint() {
        let sim = duel();
        for i in 0..2 {
            let p = sim.state().players().get(PlayerId::new(i)).unwrap();
            assert_eq!(p.human_difficulty, Some(Difficulty::Prince));
        }
        assert_eq!(sim.state().rng().gameplay.call_count(), 919);
        assert_eq!(sim.state().rng().gameplay.seed(), 1541861808);
    }

    #[test]
    fn rejects_wrong_serial_and_origin_even_if_another_unit_can_skip() {
        let sim = duel();
        let mut units = Roster::default();
        let p = sim.state().players().get(PlayerId::new(0)).unwrap();
        units.refresh(&p.units);
        let mut order = Order {
            half: 0,
            owner: 0,
            kind: "unit".into(),
            name: "skip".into(),
            actor: 65536,
            origin: [37, 16],
            target: [37, 16],
            actual: [-1, -1],
            before: 919,
            after: 919,
        };
        assert_eq!(
            command(&sim, &units, &order),
            Ok(Command::Movement(MovementOrder::SkipUnit {
                unit: p.units[0]
            }))
        );
        order.actor = 131072;
        assert!(command(&sim, &units, &order).is_err());
        order.actor = 131073;
        assert!(command(&sim, &units, &order).is_err());
    }

    #[test]
    fn chiefdom_orders_use_native_slot_indices_and_preserve_validation() {
        let mut sim = duel();
        let units = Roster::default();
        let mut o = Order {
            half: 0,
            owner: 0,
            kind: "government".into(),
            name: "GOVERNMENT_CHIEFDOM".into(),
            actor: -1,
            origin: [-1, -1],
            target: [-1, -1],
            actual: [-1, -1],
            before: 919,
            after: 919,
        };
        assert_eq!(
            command(&sim, &units, &o),
            Ok(Command::Progression(ProgressionOrder::SetGovernment {
                government: GovernmentKind::Chiefdom
            }))
        );
        o.kind = "policy".into();
        for (actor, name, slot, policy) in [
            (
                0,
                "POLICY_DISCIPLINE",
                PolicySlotKind::Military,
                PolicyKind::Discipline,
            ),
            (
                1,
                "POLICY_GOD_KING",
                PolicySlotKind::Economic,
                PolicyKind::GodKing,
            ),
        ] {
            o.actor = actor;
            o.name = name.into();
            let cmd = command(&sim, &units, &o).unwrap();
            assert_eq!(
                cmd,
                Command::Progression(ProgressionOrder::SetPolicySlots {
                    placements: vec![PolicyPlacement {
                        position: PolicyPosition { slot, index: 0 },
                        policy
                    }]
                })
            );
            // The opening player has yet to complete Code of Laws.
            assert!(sim.execute(PlayerId::new(0), cmd).is_err());
        }
        for invalid in [-1, 2] {
            o.actor = invalid;
            assert!(command(&sim, &units, &o).is_err());
        }
    }

    #[test]
    fn rejects_ambiguous_or_unknown_rule_keys() {
        let names = ["builder".to_string(), "builder".to_string()];
        assert!(named(names.iter(), "UNIT_", "UNIT_BUILDER").is_err());
        assert!(named(names.iter(), "UNIT_", "UNIT_WARRIOR").is_err());
    }
}
