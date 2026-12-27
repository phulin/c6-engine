//! Same source rules for local step checks and batched navigation projection.
use crate::{SimRuntime, modifiers};
use c6_core::{PlayerId, PlotId};
use c6_rules::{CompiledRules, DistrictDef, DistrictRole, Domain, ImprovementDef, RuleFlag};
use c6_state::{GameState, Unit};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Site {
    pub owner: Option<PlayerId>,
    pub adjacent: bool,
    pub fortified: bool,
    pub defensible: bool,
    pub tile: bool,
    pub tunnel: bool,
}

impl Site {
    pub fn new(
        owner: Option<PlayerId>,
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
            fortified,
            defensible,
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
    pub fn live(r: &CompiledRules, s: &GameState, p: PlotId) -> Self {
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
            imp,
            district.map(|d| r.district(d.kind)),
            active.is_some(),
            district.is_some_and(|d| d.max_hp > 0),
        )
    }
}

#[inline]
pub fn projects(r: &CompiledRules, s: &GameState, u: &Unit) -> bool {
    u.hp > 0
        && !u.embarked
        && (r.unit(u.kind).flags.exerts_zoc
            || modifiers::has_ability(r, s, u, RuleFlag::ExertZoneOfControl))
}

#[inline]
pub(super) fn crosses(city: bool, river: bool) -> bool {
    city || !river
}

pub(super) fn at(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    mover: &Unit,
    domain: Domain,
    to: PlotId,
) -> bool {
    at_layer(
        r,
        s,
        rt,
        mover.owner,
        (r.unit(mover.kind).layer_mask(), mover.religion),
        domain,
        to,
    )
}

pub(crate) fn military(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    domain: Domain,
    to: PlotId,
) -> bool {
    at_layer(
        r,
        s,
        rt,
        actor,
        (c6_rules::UnitDef::PRIMARY, None),
        domain,
        to,
    )
}

fn at_layer(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    (layer, religion): (u8, Option<c6_core::ReligionId>),
    domain: Domain,
    to: PlotId,
) -> bool {
    let b = s.board();
    let hostile = |site: Site| site.owner.is_some_and(|id| s.is_at_war(actor, id));
    let site = Site::live(r, s, to);
    if site.tile && hostile(site) {
        return true;
    }
    for n in b.geometry().neighbors_raw(to) {
        if n.is_none() {
            continue;
        }
        let site = Site::live(r, s, n);
        if site.adjacent && hostile(site) {
            return true;
        }
        if !rt.has_any_unit(n) || !crosses(s.city_at_plot(n).is_some(), b.crosses_river(to, n)) {
            continue;
        }
        if rt.units_at(n).filter_map(|id| s.units().get(id)).any(|u| {
            let def = r.unit(u.kind);
            u.owner != actor
                && def.layer_mask() == layer
                && def.domain == domain
                && (if layer == c6_rules::UnitDef::RELIGIOUS {
                    u.hp > 0 && u.religion != religion
                } else {
                    s.is_at_war(actor, u.owner) && projects(r, s, u)
                })
                && s.players()
                    .get(actor)
                    .is_some_and(|p| crate::visibility::sees_unit(r, s, p, u))
        }) {
            return true;
        }
    }
    false
}
