//! XP2 stores six promotion rows per governor. The first is earned at appointment.
use super::{Result, compare::Report, import::Frame, seat};
use crate::archive::ArchivedEvent as Event;
use c6_core::{CityId, PlayerId};
use c6_rules::{GovernorKind as G, GovernorPromotion as P};
use c6_sim::{Command, ProgressionOrder as Order, Simulator, WorldMut};
use serde_json::{Value, json};
use std::collections::HashMap;

type Cities = HashMap<(PlayerId, u32), CityId>;
pub type Roster = (u8, Vec<(i32, u32, Vec<usize>, Vec<(i32, u32, u8)>, u8)>);
fn governor(i: usize) -> Result<G> {
    use G::*;
    [
        Victor, Amani, Moksha, Magnus, Liang, Pingala, Reyna, Ibrahim,
    ]
    .get(i)
    .copied()
    .ok_or_else(|| format!("unknown governor {i}").into())
}
fn bit(i: usize) -> u8 {
    // Affluence, Local Informants and Reyna's two final promotions
    // occupy opposite slots in the native and simulation trees.
    1 << (match i {
        8 => 9,
        9 => 8,
        40 => 41,
        41 => 40,
        n => n,
    } % 6)
}

pub fn restore(w: &mut WorldMut<'_>, cities: &Cities, frame: &Frame) -> Result<()> {
    for (owner, (points, posts)) in frame.governors.iter().enumerate() {
        let actor = seat(owner as u32);
        let mut available = *points;
        for (host, city, skills, sites, neutralized) in posts {
            let g = governor(skills.first().ok_or("missing base ability")? / 6)?;
            available = available
                .checked_sub(skills.len() as u8)
                .ok_or("overspent governor titles")?;
            w.appoint_governor(actor, g);
            w.set_governor_neutralized(actor, g, *neutralized);
            w.set_governor_earned(actor, g, skills.iter().fold(0, |bits, &i| bits | bit(i)));
            if *host >= 0 {
                let id = cities
                    .get(&(seat(*host as u32), *city))
                    .ok_or("missing governor city")?;
                w.set_governor_assignment(actor, g, *id);
            }
            for &(raw, id, time) in sites {
                if raw >= 0
                    && let Some(&id) = cities.get(&(seat(raw as u32), id))
                {
                    w.add_governor_site(actor, g, id, time);
                }
            }
        }
        w.set_governor_titles(actor, available);
    }
    Ok(())
}

pub fn kind(a: &Event) -> Option<&str> {
    match a.name.as_deref()? {
        "player_operation" => a.type_key.as_deref().filter(|key| {
            matches!(
                *key,
                "ASSIGN_GOVERNOR" | "APPOINT_GOVERNOR" | "PROMOTE_GOVERNOR"
            )
        }),
        name @ ("assign_governor" | "appoint_governor" | "promote_governor") => Some(name),
        _ => None,
    }
}

pub enum Call {
    Issue(Order),
    Check(&'static str, Value, Value),
    Ignored,
    UnknownCity,
}

pub fn resolve(sim: &Simulator, cities: &Cities, kind: &str, a: &Event) -> Result<(G, Call)> {
    let event = a.event_index;
    let callback = a.name.as_deref() != Some("player_operation");
    let actor = seat(a.owner.ok_or("owner")?);
    let field = |key, value: rkyv::option::ArchivedOption<i64>| -> Result<i64> {
        let v = if callback {
            value.as_ref().copied()
        } else {
            a.field(key)
        };
        v.ok_or_else(|| format!("missing field {key:08x} at {event}").into())
    };
    let g = governor(field(0xaf5e1625, a.choice)? as usize)?;
    let p = sim
        .state()
        .players()
        .get(actor)
        .ok_or("unknown governor owner")?;
    let current = p.governor_assignments[g as usize];
    let call = match kind {
        "APPOINT_GOVERNOR" => Call::Issue(Order::AppointGovernor { governor: g }),
        "appoint_governor" => Call::Check("appointed", json!(true), json!(p.has_governor(g))),
        "promote_governor" | "PROMOTE_GOVERNOR" => {
            let i = field(0x6d4bd4ea, a.operation()?.promotion)? as usize;
            if governor(i / 6)? != g {
                return Err("invalid governor promotion".into());
            }
            if callback {
                Call::Check(
                    "promotion",
                    json!(true),
                    json!(p.governors.earned[g as usize] & bit(i) != 0),
                )
            } else {
                let promotion = *P::ALL
                    .iter()
                    .find(|p| p.governor() == g && p.bit() == bit(i))
                    .ok_or("invalid base promotion")?;
                Call::Issue(Order::PromoteGovernor { promotion })
            }
        }
        "ASSIGN_GOVERNOR" | "assign_governor" => {
            let raw = field(0x0483191c, a.operation()?.city_owner)?;
            let local = field(0xe5f2cf9b, a.operation()?.city)? as u32;
            // AssignGovernor ignores an invalid target. Its instance hook
            // precedes CanAssignGovernor even on duplicates and neutralization.
            if raw == -1 && local == u32::MAX {
                Call::Ignored
            } else if let Some(&city) = cities.get(&(seat(raw as u32), local)) {
                let order = Order::AssignGovernor { governor: g, city };
                if sim
                    .validate(actor, &Command::Progression(order.clone()))
                    .is_err()
                {
                    Call::Ignored
                } else if callback {
                    Call::Check("assignment", json!(city), json!(current))
                } else {
                    Call::Issue(order)
                }
            } else {
                Call::UnknownCity
            }
        }
        _ => return Err(format!("unknown governor call {kind}").into()),
    };
    Ok((g, call))
}

pub fn request(
    sim: &mut Simulator,
    report: &mut Report,
    cities: &Cities,
    kind: &str,
    a: &Event,
) -> Result<()> {
    let event = a.event_index;
    let actor = seat(a.owner.ok_or("owner")?);
    let (g, call) = resolve(sim, cities, kind, a)?;
    let entity = format!("player/{}/{g:?}", actor.index());
    match call {
        Call::Issue(order) => {
            let mut w = sim.world_mut();
            w.set_active_player(actor);
            w.set_turn(a.turn);
            let error = sim
                .execute(actor, Command::Progression(order))
                .err()
                .map(|e| format!("{e:?}"));
            report.check("governor_orders", event, &entity, "rejection", None, error);
        }
        Call::Check(field, expected, actual) => {
            report.check("governor_calls", event, &entity, field, expected, actual)
        }
        Call::UnknownCity => report.count("governor_orders").unknown += 1,
        Call::Ignored => {
            report
                .count(if a.name.as_deref() == Some("player_operation") {
                    "governor_orders"
                } else {
                    "governor_calls"
                })
                .skipped += 1
        }
    }
    Ok(())
}

// Compare native handles, including retained establishment at former posts.
// A location outside the imported city table is not an unassigned governor.
pub fn check(sim: &Simulator, report: &mut Report, cities: &Cities, frame: &Frame) -> Result<()> {
    let names: HashMap<_, _> = cities
        .iter()
        .map(|(&(p, n), &id)| (id, (p.index() as i32, n)))
        .collect();
    let name = |id: CityId| {
        if id.is_none() {
            (-1, u32::MAX)
        } else {
            names.get(&id).copied().unwrap_or((-2, u32::MAX))
        }
    };
    let event = frame.event_index;
    for (owner, (titles, posts)) in frame.governors.iter().enumerate() {
        let p = sim.state().players().get(seat(owner as u32)).unwrap();
        let entity = format!("player/{owner}");
        let spent = posts.iter().map(|post| post.2.len()).sum::<usize>();
        report.check(
            "governor_save",
            event,
            &entity,
            "titles",
            *titles as usize - spent,
            p.governor_titles as usize,
        );
        let mut earned = [0; G::COUNT];
        for &(host, city, ref skills, ref sites, neutralized) in posts {
            let g = governor(skills[0] / 6)?;
            let entity = format!("{entity}/{g:?}");
            report.check(
                "governor_save",
                event,
                &entity,
                "neutralized",
                neutralized,
                p.governors.neutralized[g as usize],
            );
            earned[g as usize] = skills.iter().fold(0, |bits, &i| bits | bit(i));
            report.check(
                "governor_save",
                event,
                &entity,
                "posting",
                (host, city),
                name(p.governor_assignments[g as usize]),
            );
            let mut want: Vec<_> = sites.iter().map(|&(raw, id, n)| ((raw, id), n)).collect();
            let mut got: Vec<_> = p
                .governors
                .sites
                .iter()
                .filter(|s| s.0 == g)
                .map(|&(_, id, n)| (name(id), n))
                .collect();
            want.sort_unstable();
            got.sort_unstable();
            report.check("governor_save", event, &entity, "progress", want, got);
        }
        report.check(
            "governor_save",
            event,
            &entity,
            "promotions",
            earned,
            p.governors.earned,
        );
    }
    Ok(())
}
