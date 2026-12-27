//! Activation visits the owner's improvement list twice. The first pass
//! moves aircraft. The second can both move aircraft and change ownership.
use super::*;
use c6_core::ImprovementKind;

fn overrun(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, p: PlotId) {
    let s = w.state();
    // Each base takes its own copy of its children at the time of the
    // visit. An earlier evacuation may have just brought a plane here.
    let children: Vec<_> = s
        .flights()
        .iter()
        .filter(|f| {
            f.base == Base::Airstrip(p) && s.units().get(f.unit).is_some_and(|u| u.owner == actor)
        })
        .map(|f| f.unit)
        .collect();
    for unit in children {
        evacuate(r, w, unit, None);
    }
}

pub(super) fn opening(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let b = w.state().board();
    let mut sites: Vec<_> = b
        .improvement_order()
        .iter()
        .copied()
        .filter(|&p| b.improvement_owner(p) == Some(actor))
        .collect();
    if !w.state().flights().is_empty() {
        for &p in &sites {
            let s = w.state();
            if is_strip(r, s, actor, p)
                && (s.board().is_improvement_pillaged(p) || occupied(r, s, actor, p))
            {
                overrun(r, w, actor, p);
            }
        }
    }

    // Linux XP2 ExecuteImprovementCaptures fixes its end at entry, but
    // RemoveImprovement shifts later plot IDs left during the walk. The
    // cursor advances past the shifted successor. The former last ID
    // remains in the vacated slot and is checked again for ownership.
    let mut live = sites.len();
    for index in 0..sites.len() {
        let p = sites[index];
        let s = w.state();
        let b = s.board();
        let Some(kind) = b.improvement(p) else {
            continue;
        };
        let def = r.improvement(kind);
        if !def.neutral_site || b.improvement_owner(p) != Some(actor) || !occupied(r, s, actor, p) {
            continue;
        }
        // Capture checks air children again before the owning-city veto.
        if def.air_slots > 0 {
            overrun(r, w, actor, p);
        }
        let s = w.state();
        if s.board().city_owner(p).is_some() {
            continue;
        }
        // Combat occupation opens the check. The last surviving primary
        // layer occupant supplies the builder, even if it is a civilian.
        let Some(owner) = s
            .units()
            .iter()
            .filter(|(_, u)| {
                u.hp > 0 && r.unit(u.kind).on_primary_layer() && position(r, s, u) == p
            })
            .max_by_key(|(id, _)| s.arrival_order(*id))
            .map(|(_, u)| u.owner)
        else {
            continue;
        };
        w.set_improvement(p, ImprovementKind::NONE);
        w.set_improvement_by(p, kind, Some(owner));
        crate::progression::constructed_improvement(r, w, p);

        if let Some(slot) = sites[..live].iter().position(|&q| q == p) {
            sites.copy_within(slot + 1..live, slot);
            live -= 1;
            if owner == actor {
                sites[live] = p;
                live += 1;
            }
        }
    }
}
