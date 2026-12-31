//! Physical XP2 card slots and the major controller's government edits.
use super::{
    Result,
    compare::Report,
    import::{Frame, key},
    seat,
};
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::{CompiledRules, PolicySlotKind as Slot};
use c6_sim::{
    Command, ProgressionOrder as Order, Simulator, WorldMut,
    progression::government::{placements, policy_positions},
    state::{PolicyPlacement, PolicyPosition},
};
use serde_json::Value;

pub type Cabinet = (String, Vec<(u8, String)>);

pub fn card(r: &CompiledRules, name: &str) -> Result<PolicyKind> {
    r.policies
        .iter()
        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
        .map(|d| d.kind)
        .ok_or_else(|| format!("unknown card {name}").into())
}

fn positions(slots: &[(u8, String)]) -> Result<Vec<PolicyPosition>> {
    let mut counts = [0; 4];
    slots
        .iter()
        .map(|(kind, _)| {
            let slot = match kind {
                0 => Slot::Economic,
                1 => Slot::Military,
                2 => Slot::Diplomatic,
                4 => Slot::Wildcard,
                _ => return Err(format!("invalid slot {kind}").into()),
            };
            let index = counts[slot as usize];
            counts[slot as usize] += 1;
            Ok(PolicyPosition { slot, index })
        })
        .collect()
}

pub fn restore(w: &mut WorldMut<'_>, f: &Frame) -> Result<()> {
    let r = w.rules();
    for (raw, (name, slots)) in f.governments.iter().enumerate() {
        let actor = seat(raw as u32);
        let gov = r
            .governments
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
            .ok_or_else(|| format!("unknown government {name}"))?;
        w.set_government(actor, gov.kind);
        let mut cards = Vec::new();
        for (position, (_, name)) in positions(slots)?.into_iter().zip(slots) {
            if !name.is_empty() {
                cards.push(PolicyPlacement {
                    position,
                    policy: card(r, name)?,
                });
            }
        }
        w.set_policy_slots(actor, &cards);
    }
    Ok(())
}

// Culture dispatches OnCivicCompleted before reporting the completion.
// The AI can change government and edit multiple slots inside that call.
// Use the reported unlock as a prerequisite for these isolated command
// checks. We do not infer civic income or completion from the next save.
pub fn unlock(sim: &mut Simulator, a: &Value, finish: bool) -> Result<()> {
    let name = key(a["type_key"].as_str().ok_or("missing unlock")?);
    let actor = seat(a["owner"].as_u64().ok_or("missing owner")? as u32);
    let r = sim.rules();
    let mut w = sim.world_mut();
    if a["name"] == "civic_completed" {
        let c = r
            .civics
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("unknown civic {name}"))?
            .kind;
        w.grant_civic(actor, c);
        w.set_policy_unlocked_this_turn(actor, true);
        if finish {
            w.finish_civic(actor, c, false);
        }
    } else {
        let t = r
            .techs
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("unknown technology {name}"))?
            .kind;
        w.grant_tech(actor, t);
        w.finish_tech(actor, t);
    }
    Ok(())
}

pub fn request(sim: &mut Simulator, report: &mut Report, actions: &[Value]) -> Result<usize> {
    let a = &actions[0];
    let raw = a["owner"].as_u64().ok_or("policy owner")?;
    let actor = seat(raw as u32);
    let event = a["event_index"].as_u64().ok_or("policy event")?;
    let mut w = sim.world_mut();
    w.set_turn(a["turn"].as_u64().ok_or("policy turn")? as u32);
    w.set_active_player(actor);
    let batch = actions.iter().take_while(|v| {
        v["step"] == a["step"]
            && (v["kind"] == "grant"
                || v["owner"] == raw
                    && matches!(
                        v["name"].as_str(),
                        Some("government" | "slot_policy" | "civic" | "civic_completed")
                    ))
    });
    if let Some(done) = batch.filter(|v| v["name"] == "civic_completed").next() {
        unlock(sim, done, false)?;
    }
    let mut len = 1;
    let order = if a["name"] == "government" {
        let government =
            GovernmentKind::new(a["choice"].as_u64().ok_or("government id")?.try_into()?);
        Order::SetGovernment { government }
    } else {
        let state = sim.state();
        let slots = policy_positions(state, state.players().get(actor).unwrap());
        let mut add = Vec::new();
        for v in actions.iter().take_while(|v| {
            v["name"] == "slot_policy" && v["owner"] == raw && v["step"] == a["step"]
        }) {
            let index = v["arg"].as_u64().ok_or("policy index")? as usize;
            let Some(&position) = slots.get(index) else {
                if !add.is_empty() {
                    break;
                }
                report.check(
                    "government_orders",
                    event,
                    &format!("player/{raw}"),
                    "slot_available",
                    true,
                    false,
                );
                return Ok(1);
            };
            add.push(PolicyPlacement {
                position,
                policy: card(sim.rules(), v["key"].as_str().ok_or("missing policy")?)?,
            });
        }
        len = add.len();
        Order::EditPolicySlots { clear: vec![], add }
    };
    let error = sim
        .execute(actor, Command::Progression(order))
        .err()
        .map(|e| format!("{e:?}"));
    for v in &actions[..len] {
        report.check(
            "government_orders",
            v["event_index"].as_u64().unwrap(),
            &format!("player/{raw}"),
            "rejection",
            None,
            error.clone(),
        );
    }
    Ok(len)
}

pub fn check(sim: &Simulator, report: &mut Report, f: &Frame) -> Result<()> {
    for (raw, (name, slots)) in f.governments.iter().enumerate() {
        let actor = seat(raw as u32);
        let entity = format!("player/{raw}");
        let s = sim.state();
        let p = s.players().get(actor).unwrap();
        let gov = p
            .government
            .is_some()
            .then(|| s.rules().government(p.government).key.as_str())
            .unwrap_or("");
        report.check(
            "government_save",
            f.event_index,
            &entity,
            "government",
            key(name).to_ascii_lowercase(),
            gov.to_owned(),
        );
        let cards = placements(s, p);
        for (i, (pos, (_, name))) in positions(slots)?.into_iter().zip(slots).enumerate() {
            let current = cards
                .iter()
                .find(|c| c.position == pos)
                .map_or("", |c| s.rules().policy(c.policy).key.as_str());
            report.check(
                "government_save",
                f.event_index,
                &entity,
                &format!("slot/{i}"),
                key(name).to_ascii_lowercase(),
                current.to_owned(),
            );
        }
        report.check(
            "government_save",
            f.event_index,
            &entity,
            "occupied",
            slots.iter().filter(|x| !x.1.is_empty()).count(),
            cards.len(),
        );
    }
    Ok(())
}
