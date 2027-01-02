//! Translate controller inputs. The result of a call is never a command input.
use super::import::{coordinate, key};
use crate::archive::{ArchivedEvent as Event, ArchivedParameters as Parameters};
use c6_core::{CityId, PlayerId, UnitId};
use c6_sim::{
    BuilderAction, CaptureDisposition, CityOrder, CombatOrder, Command, MovementOrder as M,
    ProgressionOrder as P, Simulator, UnitOrder as U,
    combat::{self, air, occupation::Action, weapons},
};
use c6_sim::{CultureOrder as C, ReligionOrder as R};

pub fn tech(s: &c6_sim::state::GameState, name: &str) -> Option<c6_core::TechKind> {
    s.rules()
        .techs
        .iter()
        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
        .map(|d| d.kind)
}

pub fn civic(s: &c6_sim::state::GameState, name: &str) -> Option<c6_core::CivicKind> {
    s.rules()
        .civics
        .iter()
        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
        .map(|d| d.kind)
}

pub fn research(sim: &c6_sim::state::GameState, request: &Event) -> Option<Command> {
    let name = request.key.as_deref()?;
    Some(Command::Progression(match request.name.as_deref()? {
        "research" => P::ChooseTech {
            tech: tech(sim, name)?,
        },
        "civic" | "next_civic" => P::ChooseCivic {
            civic: civic(sim, name)?,
        },
        _ => return None,
    }))
}

// The native parameter stream writes little-endian words after version 1.
fn words<const N: usize>(p: &Parameters) -> Option<[u32; N]> {
    wire_words(p.wire.as_deref()?)
}

pub fn wire_words<const N: usize>(wire: &str) -> Option<[u32; N]> {
    let wire = wire.strip_prefix("01000000")?;
    if wire.len() != N * 8 {
        return None;
    }
    let mut fields = [0; N];
    for (i, value) in fields.iter_mut().enumerate() {
        *value = u32::from_str_radix(wire.get(i * 8..i * 8 + 8)?, 16)
            .ok()?
            .swap_bytes();
    }
    Some(fields)
}

pub fn city(
    sim: &c6_sim::state::GameState,
    actor: PlayerId,
    city: CityId,
    request: &Event,
) -> Option<Command> {
    let p = request.operation().ok()?.parameters.as_deref();
    Some(match request.type_key.as_deref()? {
        "CITYCOMMAND_RANGE_ATTACK" => {
            use combat::strikes::Site;
            let [_, x, y] = words(p?)?;
            let combat::CombatTarget::Unit(target) =
                combat::field_target(sim, actor, coordinate(x, y).ok()?)?
            else {
                return None;
            };
            let origin = coordinate(
                request
                    .operation()
                    .ok()?
                    .origin_x
                    .as_ref()
                    .copied()?
                    .try_into()
                    .ok()?,
                request
                    .operation()
                    .ok()?
                    .origin_y
                    .as_ref()
                    .copied()?
                    .try_into()
                    .ok()?,
            )
            .ok()?;
            let site = if origin == sim.cities().get(city)?.plot {
                Site::City(city)
            } else {
                let district = sim.board().district(origin)?;
                if sim.districts().get(district)?.city != city {
                    return None;
                }
                Site::District(district)
            };
            Command::Combat(CombatOrder::Strike(site, target))
        }
        "CITYCOMMAND_DESTROY" => {
            let [_, directive] = words(p?)?;
            let disposition = match directive {
                0 => CaptureDisposition::Liberate,
                1 => CaptureDisposition::LiberatePrevious,
                2 => CaptureDisposition::Keep,
                3 => CaptureDisposition::Raze,
                _ => return None,
            };
            Command::City(CityOrder::ResolveCapture { city, disposition })
        }
        _ => return None,
    })
}

pub fn belief(sim: &c6_sim::state::GameState, value: &str) -> Option<c6_core::BeliefId> {
    let name = key(value);
    Some(
        sim.rules()
            .beliefs
            .iter()
            .find(|b| b.key.eq_ignore_ascii_case(name))?
            .id,
    )
}

pub fn player(a: &Event) -> Option<Command> {
    use c6_sim::{
        progression::great_people::{Currency, Order},
        state::congress::{EmergencyKey, EmergencyKind},
    };

    let player = |field| match u32::try_from(a.field(field)?).ok()? {
        n @ (0..=14 | 62 | 63) => Some(crate::seat(n as u32)),
        _ => None,
    };
    Some(match a.type_key.as_deref()? {
        "CHOOSE_ARTIFACT_PLAYER" => Command::Culture(C::ChooseArtifactPlayer {
            player: player(0x0483191c)?,
        }),
        "LEVY_MILITARY" => Command::Diplomacy(c6_sim::DiplomacyOrder::Levy {
            city_state: player(0x0483191c)?,
        }),
        "COMMEMORATE" => Command::Progression(P::ChooseDedication {
            dedication: *c6_rules::Dedication::ALL
                .get(usize::try_from(a.field(0x6a475e64)?).ok()?)?,
        }),
        "PATRONIZE_GREAT_PERSON" | "RECRUIT_GREAT_PERSON" => {
            let id = c6_rules::great_people::IndividualId(a.field(0x385fc342)?.try_into().ok()?);
            id.definition()?;
            Command::GreatPerson(if a.type_key.as_deref() == Some("RECRUIT_GREAT_PERSON") {
                Order::Recruit(id)
            } else {
                Order::Patronize(
                    id,
                    match a.field(0x2b8aba02)? {
                        5 => Currency::Faith,
                        2 => Currency::Gold,
                        _ => return None,
                    },
                )
            })
        }
        "WORLD_CONGRESS_DISCUSSION_SELECTION" => {
            let kind = match a.field(0xfb44138c)? {
                -1752096834 => EmergencyKind::Military,
                -789239900 => EmergencyKind::DisasterAid,
                -1606079065 => EmergencyKind::Religious,
                -1092670517 => EmergencyKind::CityState,
                -1370472309 => EmergencyKind::Nuclear,
                -1703382116 => EmergencyKind::Betrayal,
                -1928575883 => EmergencyKind::MilitaryAid,
                _ => return None,
            };
            Command::Congress(c6_sim::CongressOrder::SelectDiscussion(EmergencyKey {
                kind,
                target: player(0xba2f6c9f)?,
            }))
        }
        _ => return None,
    })
}

pub fn unit(
    sim: &Simulator,
    units: &super::compare::Units,
    unit: UnitId,
    request: &Event,
) -> Option<Command> {
    let p = request.operation().ok()?.parameters.as_deref();
    let target = || {
        coordinate(
            p?.x.as_ref().copied()?.try_into().ok()?,
            p?.y.as_ref().copied()?.try_into().ok()?,
        )
        .ok()
    };
    let flags = p.and_then(|p| p.flags.as_ref().copied()).unwrap_or(0);
    let kind = request
        .type_key
        .as_deref()
        .or_else(|| request.name.as_deref())?;
    let s = sim.state();
    let partner = || {
        if p?.component != Some(1)
            || p?.target_owner != request.owner.as_ref().copied().map(i64::from)
        {
            return None;
        }
        let owner = s.units().get(unit)?.owner;
        let id = p?.target_id.as_ref().copied()?.try_into().ok()?;
        units.get(&(owner, id)).copied()
    };
    Some(Command::Movement(match kind {
        "UNITCOMMAND_ACTIVATE_GREAT_PERSON" => {
            return Some(Command::Unit(U::ActivateGreatPerson { unit }));
        }
        "UNITOPERATION_SPREAD_RELIGION" => {
            return Some(Command::Religion(R::SpreadReligion { unit }));
        }
        "UNITOPERATION_REMOVE_HERESY" => {
            return Some(Command::Religion(R::RemoveHeresy { inquisitor: unit }));
        }
        "UNITOPERATION_RELIGIOUS_HEAL" => {
            return Some(Command::Religion(R::ReligiousHeal { unit }));
        }
        "UNITOPERATION_LAUNCH_INQUISITION" => {
            return Some(Command::Religion(R::LaunchInquisition { apostle: unit }));
        }
        "UNITOPERATION_FOUND_RELIGION" => {
            return Some(Command::Religion(R::ActivateProphet { prophet: unit }));
        }
        "UNITOPERATION_EVANGELIZE_BELIEF" => {
            return Some(Command::Religion(R::Evangelize { apostle: unit }));
        }
        "UNITOPERATION_EXCAVATE" => return Some(Command::Culture(C::ExtractArtifact { unit })),
        "UNITOPERATION_DESIGNATE_PARK" => {
            // Windows supplies the naturalist's tile, which may be any
            // corner. Resolve the non-overlapping ranked park containing it.
            let tile = target()?;
            let u = s.units().get(unit)?;
            let city = s.cities().get(s.board().city_owner(tile)?)?;
            let north = city
                .territory
                .iter()
                .copied()
                .find(|&tip| c6_sim::progression::parks::prepare(s, u.owner, unit, tip).is_some())
                .unwrap_or(tile);
            return Some(Command::Culture(C::CreatePark {
                naturalist: unit,
                north,
            }));
        }
        "UNITOPERATION_TOURISM_BOMB" => {
            return Some(Command::Culture(C::PerformConcert {
                unit,
                target: Some(target()?),
            }));
        }
        "finish_moves" => M::FinishMoves { unit },
        "UNITOPERATION_MOVE_TO" => {
            let destination = if p?.x == Some(-9999) && p?.y == Some(-9999) {
                c6_core::PlotId::NONE
            } else {
                target()?
            };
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
                    avoid_hostile: flags & 2 != 0,
                }
            } else if flags & 8 != 0 {
                M::SafeMove { unit, destination }
            } else {
                M::MoveTo { unit, destination }
            }
        }
        "UNITOPERATION_FORTIFY" => M::FortifyUnit { unit },
        "UNITOPERATION_SKIP_TURN" => M::SkipUnit { unit },
        "UNITOPERATION_SWAP_UNITS" => M::SwapUnits {
            avoid_danger: flags & 8 != 0,
            unit,
            to: target()?,
        },
        "UNITCOMMAND_ENTER_FORMATION" => M::Escort {
            guard: unit,
            charge: partner()?,
        },
        "UNITCOMMAND_FORM_CORPS" | "UNITCOMMAND_FORM_ARMY" => {
            use c6_rules::MilitaryFormation::{Corps, Single};
            let reinforcement = partner()?;
            let ranks = (
                s.units().get(unit)?.formation,
                s.units().get(reinforcement)?.formation,
            );
            match (kind, ranks) {
                ("UNITCOMMAND_FORM_CORPS", (Single, Single))
                | ("UNITCOMMAND_FORM_ARMY", (Single, Corps) | (Corps, Single)) => (),
                _ => return None,
            }
            return Some(Command::Unit(U::MergeUnits {
                primary: unit,
                reinforcement,
            }));
        }
        "UNITCOMMAND_CONDEMN_HERETIC" => {
            return Some(Command::Combat(CombatOrder::Occupy(unit, Action::Condemn)));
        }
        "UNITCOMMAND_PLUNDER_TRADE_ROUTE" => {
            return Some(Command::Combat(CombatOrder::Occupy(unit, Action::Plunder)));
        }
        "UNITOPERATION_AIR_ATTACK" => {
            return Some(Command::Combat(CombatOrder::AirAttack {
                attacker: unit,
                plot: target()?,
            }));
        }
        "UNITOPERATION_REBASE" => return Some(Command::Air(air::rebase_at(s, unit, target()?)?)),
        "UNITOPERATION_WMD_STRIKE" => {
            let [_, hash, x, y] = words(p?)?;
            let device = match hash {
                0x578a381d => c6_rules::Device::Thermonuclear,
                _ => return None,
            };
            return Some(Command::Launch(weapons::Strike {
                device,
                launcher: weapons::Launcher::Unit(unit),
                target: coordinate(x, y).ok()?,
            }));
        }
        "UNITCOMMAND_EXIT_FORMATION" => M::BreakEscort { unit },
        "UNITOPERATION_RANGE_ATTACK" => {
            return Some(Command::Combat(CombatOrder::RangeAttack {
                attacker: unit,
                plot: target()?,
            }));
        }
        "UNITOPERATION_COASTAL_RAID" => {
            return Some(Command::Combat(CombatOrder::CoastalRaid {
                unit,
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
                "UNITCOMMAND_DELETE" => U::Delete { unit },
                "UNITCOMMAND_WONDER_PRODUCTION" => U::WonderProduction { unit },
                "UNITOPERATION_BUILD_ROUTE" if p?.item.as_deref() == Some("ROUTE_ANCIENT_ROAD") => {
                    U::BuildRoute { engineer: unit }
                }
                "UNITOPERATION_MAKE_TRADE_ROUTE" => {
                    let [_, dx, dy, ox, oy, resource] = words(p?)?;
                    if resource != u32::MAX || coordinate(ox, oy).ok()? != s.units().get(unit)?.plot
                    {
                        return None;
                    }
                    let (destination, _) = s.city_at_plot(coordinate(dx, dy).ok()?)?;
                    U::EstablishTradeRoute {
                        trader: unit,
                        destination,
                    }
                }
                "UNITOPERATION_BUILD_IMPROVEMENT" | "UNITOPERATION_BUILD_IMPROVEMENT_ADJACENT" => {
                    let name = key(p?.item.as_deref()?);
                    let improvement = sim
                        .rules()
                        .improvements
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(name))?
                        .kind;
                    if kind == "UNITOPERATION_BUILD_IMPROVEMENT_ADJACENT" {
                        U::ImproveAdjacent {
                            builder: unit,
                            plot: target()?,
                            improvement,
                        }
                    } else {
                        U::ImproveTile {
                            builder: unit,
                            improvement,
                        }
                    }
                }
                "UNITCOMMAND_PROMOTE" => {
                    let promotion = promotion(sim, p?)?;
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

pub fn spy(sim: &Simulator, spy: u16, a: &Event) -> Option<Command> {
    use c6_rules::Mission;
    use c6_sim::espionage::Order;
    let p = a.operation().ok()?.parameters.as_deref();
    Some(Command::Espionage(match a.type_key.as_deref()? {
        "UNITCOMMAND_DELETE" => Order::Disband { spy },
        "UNITCOMMAND_PROMOTE" => Order::Promote {
            spy,
            promotion: promotion(sim, p?)?,
        },
        "SET_ESCAPE_ROUTE" => {
            let index = u64::try_from(a.field(0x5fae19ef)?).ok()?;
            let route = sim
                .rules()
                .districts
                .iter()
                .find(|d| u64::from(d.collection_index) == index)?
                .kind;
            Order::Escape { spy, route }
        }
        "UNITOPERATION_SPY_TRAVEL_NEW_CITY" => {
            let plot = coordinate(
                p?.x.as_ref().copied()?.try_into().ok()?,
                p?.y.as_ref().copied()?.try_into().ok()?,
            )
            .ok()?;
            let (city, _) = sim.state().city_at_plot(plot)?;
            Order::Dispatch { spy, city }
        }
        kind => Order::Operate {
            spy,
            mission: match kind {
                "UNITOPERATION_SPY_GAIN_SOURCES" => Mission::GainSources,
                "UNITOPERATION_SPY_STEAL_TECH_BOOST" => Mission::StealTechBoost,
                "UNITOPERATION_SPY_GREAT_WORK_HEIST" => Mission::GreatWorkHeist,
                "UNITOPERATION_SPY_NEUTRALIZE_GOVERNOR" => Mission::NeutralizeGovernor,
                "UNITOPERATION_SPY_LISTENING_POST" => Mission::ListeningPost,
                "UNITOPERATION_SPY_SIPHON_FUNDS" => Mission::SiphonFunds,
                "UNITOPERATION_SPY_RECRUIT_PARTISANS" => Mission::RecruitPartisans,
                "UNITOPERATION_SPY_SABOTAGE_PRODUCTION" => Mission::SabotageProduction,
                "UNITOPERATION_SPY_DISRUPT_ROCKETRY" => Mission::DisruptRocketry,
                _ => return None,
            },
        },
    }))
}

fn promotion(sim: &Simulator, p: &Parameters) -> Option<c6_core::PromotionKind> {
    let name = key(p.item.as_deref()?);
    Some(
        sim.rules()
            .promotions
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(name))?
            .kind,
    )
}
