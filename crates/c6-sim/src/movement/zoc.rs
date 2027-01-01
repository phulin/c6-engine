//! Same source rules for local step checks and batched navigation projection.
use crate::modifiers;
use crate::state::{GameState, Unit};
use c6_core::{PlayerId, PlotId};
use c6_rules::{DistrictDef, DistrictRole, Domain, ImprovementDef, RuleFlag};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Site {
    pub owner: Option<PlayerId>,
    pub vegetation: bool,
    pub adjacent: bool,
    pub adjacent_damage: bool,
    pub fortified: bool,
    pub defensible: bool,
    pub tile: bool,
    pub tunnel: bool,
}

impl Site {
    pub fn new(
        owner: Option<PlayerId>,
        feature: c6_rules::Feature,
        improvement: Option<&ImprovementDef>,
        district: Option<&DistrictDef>,
        active: bool,
        garrison: bool,
    ) -> Self {
        let fortified = district.is_some_and(|d| d.role == DistrictRole::Center || d.defensible);
        let defensible = district
            .is_some_and(|d| d.role == DistrictRole::Center || active && d.defensible && garrison);
        Self {
            owner,
            vegetation: feature.vegetation(),
            fortified,
            defensible,
            adjacent_damage: improvement.is_some_and(|d| d.adjacent_movement_damage > 0),
            adjacent: improvement.is_some_and(|d| d.adjacent_movement_damage > 0) || defensible,
            tile: improvement.is_some_and(|d| d.movement_damage > 0),
            tunnel: improvement.is_some_and(|d| d.tunnel),
        }
    }
    pub fn guarded(self, actor: PlayerId, war: impl Fn(PlayerId) -> bool) -> Option<bool> {
        let owner = self.owner.filter(|&o| o != actor)?;
        let hostile = war(owner);
        (if hostile {
            self.defensible
        } else {
            self.fortified
        })
        .then_some(hostile)
    }
    pub fn live(s: &GameState, p: PlotId) -> Self {
        let r = s.rules();
        let b = s.board();
        let imp = b
            .improvement(p)
            .filter(|_| !b.is_improvement_pillaged(p))
            .map(|k| r.improvement(k));
        let district = b.district(p).and_then(|id| s.districts().get(id));
        let active = district.filter(|d| {
            d.completed && !d.pillaged || r.district(d.kind).role == DistrictRole::Center
        });
        Self::new(
            b.owner(p),
            b.feature(p),
            imp,
            district.map(|d| r.district(d.kind)),
            active.is_some(),
            district.is_some_and(|d| d.max_hp > 0),
        )
    }
}

#[inline]
pub fn projects(s: &GameState, u: &Unit) -> bool {
    let r = s.rules();
    u.hp > 0
        && !u.embarked
        && (r.unit(u.kind).flags.exerts_zoc
            || modifiers::has_ability(s, u, RuleFlag::ExertZoneOfControl))
}

#[inline]
pub(super) fn crosses(city: bool, river: bool) -> bool {
    city || !river
}

pub(super) fn at(
    state: &crate::state::GameState,
    mover: &Unit,
    domain: Domain,
    to: PlotId,
    arrival: bool,
    goal: PlotId,
) -> bool {
    at_layer(
        state,
        mover.owner,
        (state.rules().unit(mover.kind).layer_mask(), mover.religion),
        domain,
        to,
        (arrival || mover.plot == to).then_some(mover),
        goal,
    )
}

pub(crate) fn military(
    state: &crate::state::GameState,
    actor: PlayerId,
    domain: Domain,
    to: PlotId,
) -> bool {
    at_layer(
        state,
        actor,
        (c6_rules::UnitDef::PRIMARY, None),
        domain,
        to,
        None,
        PlotId::NONE,
    )
}

fn at_layer(
    state: &crate::state::GameState,
    actor: PlayerId,
    (layer, religion): (u16, Option<c6_core::ReligionId>),
    domain: Domain,
    to: PlotId,
    arriving: Option<&Unit>,
    goal: PlotId,
) -> bool {
    let r = state.rules();

    let b = state.board();
    let hostile = |site: Site| site.owner.is_some_and(|id| state.is_at_war(actor, id));
    let site = Site::live(state, to);
    if site.tile && hostile(site) {
        return true;
    }
    let mut controlled = false;
    let mut exempt = false;
    for n in b.geometry().neighbors_raw(to) {
        if n.is_none() {
            continue;
        }
        let site = Site::live(state, n);
        if site.adjacent && hostile(site) {
            if site.adjacent_damage || goal.is_none() {
                return true;
            }
            controlled = true;
            exempt |= n == goal;
            continue;
        }
        if !state.has_any_unit(n)
            || !crosses(state.city_at_plot(n).is_some(), b.crosses_river(to, n))
        {
            continue;
        }
        if state
            .units_at(n)
            .filter_map(|id| state.units().get(id))
            .any(|u| {
                let def = r.unit(u.kind);
                // Planning checks the prospective first ring before placement.
                let detected = || {
                    state
                        .players()
                        .get(actor)
                        .is_some_and(|p| crate::visibility::sees_unit(state, p, u))
                        || arriving.is_some_and(|m| {
                            crate::visibility::foreign_visible_with_detection(r, u)
                                && crate::visibility::sight_range(state, m) > 0
                        })
                };
                u.owner != actor
                    && def.layer_mask() == layer
                    && def.domain == domain
                    && (if layer == c6_rules::UnitDef::RELIGIOUS {
                        u.hp > 0 && u.religion != religion
                    } else {
                        state.is_at_war(actor, u.owner) && projects(state, u)
                    })
                    && detected()
            })
        {
            if goal.is_none() {
                return true;
            }
            controlled = true;
            exempt |= n == goal;
        }
    }
    controlled && !exempt
}

/// Unit::Manager::DestroyUnit rechecks locked formations on the six
/// neighboring plots of the same layer. Another controller can keep the
/// formation pinned. Ordinary sight losses do not release a lock.
pub(crate) fn release_after_removal(
    w: &mut crate::WorldMut,
    kind: c6_core::UnitKind,
    plot: PlotId,
) {
    let r = w.rules();
    let layer = r.unit(kind).layer_mask();
    for p in w.state().board().geometry().neighbors_raw(plot) {
        if p.is_none() {
            continue;
        }
        for other in w.state().units_at(p).collect::<Vec<_>>() {
            let s = w.state();
            let Some(u) = s.units().get(other) else {
                continue;
            };
            if u.moved_into_zoc
                && u.plot == p
                && r.unit(u.kind).layer_mask() == layer
                && !super::is_in_enemy_zoc(w.state(), other, p, u.embarked)
            {
                w.set_unit_moved_into_zoc(other, false);
            }
        }
    }
}
