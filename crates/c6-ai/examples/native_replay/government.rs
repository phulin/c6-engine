//! Physical XP2 card slots and the major controller's government edits.
use super::{
    Result,
    compare::Report,
    import::{Frame, key},
    seat,
};
use crate::archive::{ArchivedEvent as Event, ArchivedKind as Kind};
use c6_core::PolicyKind;
use c6_rules::{CompiledRules, PolicySlotKind as Slot};
use c6_sim::{
    Simulator, WorldMut,
    progression::government::placements,
    state::{PolicyPlacement, PolicyPosition},
};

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
// The isolated check uses that callback's own civic as a prerequisite.
// The subsequent completion report also covers players without a callback.
pub fn unlock(sim: &mut Simulator, a: &Event) -> Result<()> {
    let review = matches!(a.kind, Kind::Review);
    let name = key((if review {
        a.civic.as_deref()
    } else {
        a.type_key.as_deref()
    })
    .ok_or("missing unlock")?);
    let actor = seat(a.owner.ok_or("missing owner")?);
    let r = sim.rules();
    let mut w = sim.world_mut();
    if review || a.name.as_deref() == Some("civic_completed") {
        let c = r
            .civics
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("unknown civic {name}"))?
            .kind;
        if w.grant_civic(actor, c) || review {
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
