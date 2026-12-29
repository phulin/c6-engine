//! Fabricate Scandal removes real envoys from the largest delegations first.
use super::{GameState, PlayerId, PlayerKind, Station, WorldMut};

fn rivals(state: &GameState, actor: PlayerId) -> impl Iterator<Item = PlayerId> + '_ {
    state.players().iter().filter_map(move |(id, p)| {
        (id != actor && p.alive && p.kind == PlayerKind::Major).then_some(id)
    })
}

pub(super) fn available(state: &GameState, actor: PlayerId, minor: PlayerId) -> bool {
    state
        .players()
        .get(minor)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
        && rivals(state, actor).any(|id| state.diplomacy().get(id, minor).envoys_sent > 0)
}

pub(super) fn resolve(
    rules: &c6_rules::CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    station: Station,
    rank: u8,
) {
    let minor = station.owner;
    let mut delegations: Vec<_> = rivals(w.state(), actor)
        .map(|id| (id, w.state().diplomacy().get(id, minor).envoys_sent))
        .collect();
    for &(id, _) in &delegations {
        if w.state()
            .players()
            .get(id)
            .is_some_and(|p| p.governor_at(station.city).is_some())
        {
            let before = crate::diplomacy::influence::Influence::before(w.state(), minor, id);
            w.unassign_governor(id, station.city);
            crate::diplomacy::loyalty::refresh_trend(rules, w, station.city);
            before.resolve(rules, w, id);
        }
    }
    let mut remaining = usize::from(super::briefing::envoys(rank));
    let mut tied = Vec::new();
    while remaining > 0 {
        let largest = delegations
            .iter()
            .map(|&(_, count)| count)
            .max()
            .unwrap_or(0);
        if largest == 0 {
            break;
        }
        tied.clear();
        tied.extend(
            delegations
                .iter()
                .enumerate()
                .filter_map(|(i, &(_, n))| (n == largest).then_some(i)),
        );
        if remaining < tied.len() {
            // XP2 visits tied challengers in seat order, then the original
            // front-runner. Only a partial final round consumes random draws.
            tied.rotate_left(1);
            for _ in 0..remaining {
                let i = w.gameplay_rng().below(tied.len() as u32) as usize;
                delegations[tied.remove(i)].1 -= 1;
            }
            break;
        }
        remaining -= tied.len();
        for &i in &tied {
            delegations[i].1 -= 1;
        }
    }
    for (id, kept) in delegations {
        let lost = w.state().diplomacy().get(id, minor).envoys_sent - kept;
        if lost > 0 {
            let before = crate::diplomacy::influence::Influence::before(w.state(), minor, id);
            w.remove_envoys(id, minor, lost);
            w.spy_notice(
                id,
                station.city,
                super::NoticeKind::EnemyOperation(super::Mission::FabricateScandal),
            );
            before.resolve(rules, w, id);
        }
    }
}
