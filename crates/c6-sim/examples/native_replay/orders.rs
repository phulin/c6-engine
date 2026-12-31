//! Translate controller inputs. The result of a call is never a command input.
use super::import::{coordinate, key};
use c6_core::UnitId;
use c6_sim::{
    BuilderAction, CombatOrder, Command, MovementOrder as M, ProgressionOrder as P, Simulator,
    UnitOrder as U,
};
use serde_json::Value;

pub fn research(sim: &Simulator, request: &Value) -> Option<Command> {
    let name = key(request["key"].as_str()?);
    let r = sim.rules();
    Some(Command::Progression(match request["name"].as_str()? {
        "research" => P::ChooseTech {
            tech: r
                .techs
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(name))?
                .kind,
        },
        "civic" | "next_civic" => P::ChooseCivic {
            civic: r
                .civics
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(name))?
                .kind,
        },
        _ => return None,
    }))
}

pub fn unit(
    sim: &Simulator,
    units: &super::compare::Units,
    unit: UnitId,
    request: &Value,
) -> Option<Command> {
    let p = &request["parameters"];
    let target = || {
        coordinate(
            p["x"].as_u64()?.try_into().ok()?,
            p["y"].as_u64()?.try_into().ok()?,
        )
        .ok()
    };
    let flags = p["flags"].as_i64().unwrap_or(0);
    let kind = request["type_key"]
        .as_str()
        .or_else(|| request["name"].as_str())?;
    Some(Command::Movement(match kind {
        "finish_moves" => M::FinishMoves { unit },
        "UNITOPERATION_MOVE_TO" => {
            let destination = target()?;
            if flags & 16 != 0 {
                M::AttackMove { unit, destination }
            } else if flags & 64 != 0 {
                M::ExploreTo {
                    unit,
                    destination,
                    ignore_future_blockers: flags & 4096 != 0,
                }
            } else if flags & 4096 != 0 {
                M::ProjectedMove {
                    unit,
                    destination,
                    known_only: flags & 1 != 0,
                    avoid_land_danger: flags & 8 != 0,
                }
            } else {
                M::MoveTo { unit, destination }
            }
        }
        "UNITOPERATION_FORTIFY" => M::FortifyUnit { unit },
        "UNITOPERATION_SKIP_TURN" => M::SkipUnit { unit },
        "UNITOPERATION_SWAP_UNITS" => M::SwapUnits {
            unit,
            to: target()?,
        },
        "UNITCOMMAND_ENTER_FORMATION"
            if p["component"] == 1 && p["target_owner"] == request["owner"] =>
        {
            let owner = sim.state().units().get(unit)?.owner;
            let target = p["target_id"].as_u64()?.try_into().ok()?;
            M::Escort {
                guard: unit,
                charge: *units.get(&(owner, target))?,
            }
        }
        "UNITCOMMAND_EXIT_FORMATION" => M::BreakEscort { unit },
        "UNITOPERATION_RANGE_ATTACK" => {
            return Some(Command::Combat(CombatOrder::Attack {
                attacker: unit,
                mode: c6_rules::AttackMode::Ranged,
                plot: target()?,
            }));
        }
        "UNITOPERATION_PILLAGE" => return Some(Command::Combat(CombatOrder::Pillage { unit })),
        _ => {
            return Some(Command::Unit(match kind {
                "UNITOPERATION_FOUND_CITY" => U::FoundCity {
                    settler: unit,
                    name: String::new(),
                },
                "UNITOPERATION_BUILD_IMPROVEMENT" => {
                    let name = key(p["item"].as_str()?);
                    let improvement = sim
                        .rules()
                        .improvements
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(name))?
                        .kind;
                    U::ImproveTile {
                        builder: unit,
                        improvement,
                    }
                }
                "UNITCOMMAND_PROMOTE" => {
                    let name = key(p["item"].as_str()?);
                    let promotion = sim
                        .rules()
                        .promotions
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(name))?
                        .kind;
                    U::PromoteUnit { unit, promotion }
                }
                "UNITCOMMAND_UPGRADE" => U::UpgradeUnit { unit },
                _ => U::BuilderAction {
                    builder: unit,
                    action: match kind {
                        "UNITOPERATION_HARVEST_RESOURCE" => BuilderAction::HarvestResource,
                        "UNITOPERATION_REMOVE_FEATURE" => BuilderAction::RemoveFeature,
                        "UNITOPERATION_REMOVE_IMPROVEMENT" => BuilderAction::RemoveImprovement,
                        "UNITOPERATION_REPAIR" => BuilderAction::RepairImprovement,
                        _ => return None,
                    },
                },
            }));
        }
    }))
}
