//! Instant resolutions act once. Ongoing effects read Congress outcomes.
use c6_state::{
    WorldMut,
    congress::{Resolution, Target},
};
pub(super) fn apply(w: &mut WorldMut<'_>, winner: Resolution) {
    match winner.target {
        Target::Player(id) => {
            w.player_mut(id)
                .unwrap()
                .change_diplomatic_victory_points(if winner.support { 2 } else { -2 });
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

pub(super) fn previous_layouts(
    r: &c6_rules::CompiledRules,
    w: &WorldMut<'_>,
    next: &[Resolution],
) -> Vec<crate::progression::government::Layout> {
    w.state()
        .players()
        .iter()
        .filter_map(|(id, p)| {
            let target = Target::Government(p.government);
            (p.alive
                && (w.state().congress().outcome(target).is_some()
                    || next.iter().any(|n| n.target == target)))
            .then_some(id)
        })
        .map(|id| crate::progression::government::Layout::before_resolution(r, w.state(), id))
        .collect()
}
