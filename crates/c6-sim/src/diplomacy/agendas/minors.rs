//! Iron Crown watches the subject's wars and envoy changes. Delian
//! League and City-State Ally listen only to the subject's envoys.
use super::*;
use c6_rules::Leader::{Frederick, Pericles};

fn competes(p: &crate::state::Player) -> bool {
    p.leader == Some(Pericles)
        || p.random_agendas()
            .contains(&Some(RandomAgenda::CityStateAlly))
}

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if p.leader != Some(Frederick) && !competes(p) {
        return;
    }
    let d = s.diplomacy();
    let mut req = d.requirements(owner, other);
    if req.minor_contact_mature || s.turn().saturating_sub(d.get(owner, other).met_turn) < 10 {
        return;
    }
    req.minor_contact_mature = true;
    w.set_requirements(owner, other, req);
    sample(w, owner, other);
}

pub(in crate::diplomacy) fn changed(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    war_opponent: Option<PlayerId>,
) {
    for i in 0..w.state().diplomacy().tracked_pairs().len() {
        let s = w.state();
        let (owner, other, ref req) = s.diplomacy().tracked_pairs()[i];
        if req.minor_contact_mature
            && (other == actor || Some(other) == war_opponent)
            && s.players()
                .get(owner)
                .is_some_and(|p| p.alive && (war_opponent.is_none() || p.leader == Some(Frederick)))
        {
            sample(w, owner, other);
        }
    }
}

fn sample(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let minors = || {
        s.players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::CityState)
    };
    if s.players().get(owner).unwrap().leader == Some(Frederick) {
        let conquered = s.players().get(other).unwrap().cities.iter().any(|&id| {
            s.cities()
                .get(id)
                .and_then(|c| s.players().get(c.original_owner))
                .is_some_and(|p| matches!(p.kind, PlayerKind::CityState | PlayerKind::FreeCities))
        });
        let involved = conquered
            || minors().any(|(id, _)| s.is_at_war(other, id) || s.suzerain(id) == Some(other));
        apply(
            w,
            owner,
            other,
            [UninvolvedMinors, InvolvedMinors],
            Some(if involved { Low } else { High }),
        );
    } else {
        let mut score = Some(High);
        for (id, _) in minors() {
            let ours = s.effective_envoys(owner, id);
            let theirs = s.effective_envoys(other, id);
            if ours != 0 && theirs > 0 {
                if theirs > ours / 2 {
                    score = Some(Low);
                    break;
                }
                score = None;
            }
        }
        apply(
            w,
            owner,
            other,
            [NoEnvoyCompetition, EnvoyCompetition],
            score,
        );
    }
}
