//! XP2 PlayerIsNeighbor and the territorial war casus belli.
use crate::WorldMut;
use crate::state::{GameState, PlayerKind, diplomacy::OpinionScore};
use c6_core::{EntityId, PlayerId};
use c6_rules::modifier::opinion::Opinion;

/// AreAdjacentEmpires counts distinct cities of the observer. One
/// opposing center can satisfy the distance test for both of them.
pub(crate) fn adjacent(s: &GameState, owner: PlayerId, other: PlayerId) -> bool {
    let ours = &s.players().get(owner).unwrap().cities;
    let theirs = &s.players().get(other).unwrap().cities;
    let center = |id| s.cities().get(id).unwrap().plot;
    ours.iter()
        .filter(|&&a| {
            theirs
                .iter()
                .any(|&b| s.board().geometry().distance(center(a), center(b)) <= 10)
        })
        .nth(1)
        .is_some()
}

fn apply(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, kinds: [Opinion; 2]) {
    let nearby = w.state().diplomacy().requirements(owner, other).neighbor;
    for (kind, active) in kinds.into_iter().zip([nearby, !nearby]) {
        if w.state().diplomacy().opinion(owner, other, kind).active == active {
            continue;
        }
        w.set_opinion(
            owner,
            other,
            kind,
            OpinionScore {
                value: if active { kind.def().amount } else { 0 },
                active,
                turns_since_change: 0,
            },
        );
    }
}

/// PlayerMetXTurnsAgo becomes permanent on the owner's turn start.
/// Subsequent city events can change the score between activations.
pub(super) fn activate(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    other: PlayerId,
    kinds: [Opinion; 2],
) {
    let s = w.state();
    let rel = s.diplomacy().get(owner, other);
    if rel.met && s.turn().saturating_sub(rel.met_turn) >= 10 {
        apply(w, owner, other, kinds);
    }
}

pub(crate) fn city_changed(w: &mut WorldMut<'_>, player: PlayerId) {
    refresh(w, player, false);
}

pub(crate) fn revived(w: &mut WorldMut<'_>, player: PlayerId) {
    refresh(w, player, true);
}

fn refresh(w: &mut WorldMut<'_>, player: PlayerId, revival: bool) {
    let count = w.state().players().slot_count();
    for index in 0..count {
        let owner = PlayerId::from_index(index);
        let Some(p) = w.state().players().get(owner) else {
            continue;
        };
        let Some(kinds) = p.leader.and_then(c6_rules::Leader::neighbor_opinions) else {
            continue;
        };
        if !p.alive || p.kind != PlayerKind::Major {
            continue;
        }
        for i in 0..count {
            let other = PlayerId::from_index(i);
            if other == owner || (player != owner && player != other) {
                continue;
            }
            let s = w.state();
            if !s
                .players()
                .get(other)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
            {
                continue;
            }
            let d = s.diplomacy();
            let mut req = d.requirements(owner, other);
            let nearby = adjacent(s, owner, other);
            if req.neighbor == nearby && !revival {
                continue;
            }
            let active = kinds
                .iter()
                .any(|&kind| d.opinion(owner, other, kind).active);
            req.neighbor = nearby;
            w.set_requirements(owner, other, req);
            if revival {
                activate(w, owner, other, kinds);
            } else if active {
                apply(w, owner, other, kinds);
            }
        }
    }
}
