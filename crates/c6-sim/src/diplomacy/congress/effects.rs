//! Instant resolutions act once. Ongoing effects read Congress outcomes.
use c6_state::{
    WorldMut,
    congress::{Resolution, Target},
};
pub(super) fn apply(w: &mut WorldMut<'_>, winner: Resolution) {
    match winner.target {
        Target::Player(id) => {
            let mut p = w.player_mut(id).unwrap();
            let points = p.diplomatic_victory_points;
            p.diplomatic_victory_points = if winner.support {
                points.saturating_add(2)
            } else {
                points.saturating_sub(2)
            };
        }
        Target::Trade(id) if !winner.support => {
            let others: Vec<_> = w
                .state()
                .players()
                .iter()
                .filter_map(|(other, p)| {
                    (other != id && p.kind == c6_state::PlayerKind::Major).then_some(other)
                })
                .collect();
            for other in others {
                crate::economy::trade::cancel_routes_between(w, id, other);
            }
        }
        Target::Arms(id) => {
            if winner.support {
                let weapons = w.state().players().get(id).unwrap().arsenal.weapons;
                let majors: Vec<_> = w
                    .state()
                    .players()
                    .iter()
                    .filter_map(|(id, _)| super::major(w.state(), id).then_some(id))
                    .collect();
                for major in majors {
                    w.edit_arsenal(major, |a| a.weapons = weapons);
                }
            } else {
                w.edit_arsenal(id, |a| a.weapons = [0; 2]);
            }
        }
        _ => {}
    }
    w.edit_congress(|session| session.resolutions.push(winner));
}

// Adding and removing government slots both clear existing cards and
// reopen policy changes for users of the government.
pub(super) fn reset_policies(
    r: &c6_rules::CompiledRules,
    w: &mut WorldMut<'_>,
    next: &[Resolution],
) {
    let changed: Vec<_> = w
        .state()
        .players()
        .iter()
        .filter_map(|(id, p)| {
            let target = Target::Government(p.government);
            (p.alive
                && (w.state().congress().outcome(target).is_some()
                    || next.iter().any(|n| n.target == target)))
            .then_some(id)
        })
        .collect();
    for actor in changed {
        let mut p = w.player_mut(actor).unwrap();
        p.active_policies.clear();
        p.policy_unlocked_this_turn = true;
        drop(p);
        crate::movement::borders::policies(r, w, actor);
    }
}
