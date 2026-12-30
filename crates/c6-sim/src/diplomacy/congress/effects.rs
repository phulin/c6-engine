//! Instant resolutions act once. Ongoing effects read Congress outcomes.
use crate::WorldMut;
use crate::progression::government::Layout;
use c6_rules::CompiledRules;
use crate::state::congress::{Resolution, Target};

// Removing the old wildcard and adding a new one are separate BuildSlots
// calls, even if exactly the same government wins both sessions.
fn layouts(r: &CompiledRules, w: &WorldMut<'_>, target: Target) -> Vec<Layout> {
    let Target::Government(gov) = target else {
        return Vec::new();
    };
    w.state()
        .players()
        .iter()
        .filter(|(id, p)| p.government == gov && super::major(w.state(), *id))
        .map(|(id, _)| Layout::before_resolution(r, w.state(), id))
        .collect()
}

pub(super) fn expire(r: &CompiledRules, w: &mut WorldMut<'_>) -> Vec<Resolution> {
    let old = w
        .state()
        .congress()
        .resolutions
        .iter()
        .find(|x| matches!(x.target, Target::Government(_)))
        .map(|x| layouts(r, w, x.target))
        .unwrap_or_default();
    let mut previous = Vec::new();
    w.edit_congress(|c| previous = std::mem::take(&mut c.resolutions));
    for resolution in &previous {
        if let Target::Migration(owner) = resolution.target {
            // Both signs of the treaty pair +51 with -52 ticks.
            for city in w.state().players().get(owner).unwrap().cities.clone() {
                w.edit_city(city, |c| c.growth_rounding_q8 -= 1);
            }
        }
    }
    for layout in old {
        layout.rebuild(r, w);
    }
    previous
}

pub(super) fn apply(r: &CompiledRules, w: &mut WorldMut<'_>, winner: Resolution) {
    let old = layouts(r, w, winner.target);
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
                    (other != id && p.kind == crate::state::PlayerKind::Major).then_some(other)
                })
                .collect();
            w.cancel_trade_pairs(id, &others);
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
    // Promote the next order against the laws in force at this point
    // in the agenda. A later district ban does not interrupt it.
    if let Target::PowerPlant(plant) = winner.target
        && winner.support
    {
        crate::economy::congress::ban_plant(r, w, plant);
    }
    for layout in old {
        layout.rebuild(r, w);
    }
}
