//! History for XP2 unit creation, military formations, promotion and combat.
use super::{Moment, record_with_rules as record};
use crate::WorldMut;
use c6_core::{PlayerId, UnitId, UnitKind};
use c6_rules::{CompiledRules, Domain, GreatPersonClass, MilitaryFormation};
use crate::state::{MomentKey, PlayerKind};

pub(crate) fn created(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, kind: UnitKind) {
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    if p.kind != PlayerKind::Major {
        return;
    }
    let d = r.unit(kind);
    let unique = d.flags.unique && p.unique_units.contains(kind.index());
    let strategic = d.prereq_resource.filter(|_| {
        (!d.flags.unique || unique)
            && !d.flags.untrainable
            && r.leader(p.leader).is_none_or(|l| l.unit(kind) == kind)
    });
    if unique {
        record(r, w, actor, Moment::First(MomentKey::UniqueUnit(kind)));
    }
    if let Some(resource) = strategic {
        super::record_event(
            r,
            w,
            actor,
            Moment::First(MomentKey::StrategicUnit(resource)),
            Some(kind),
        );
    }
    match d.domain {
        Domain::Sea => {
            super::record_event(r, w, actor, Moment::First(MomentKey::FirstShip), Some(kind))
        }
        Domain::Air => super::record_event(
            r,
            w,
            actor,
            Moment::First(MomentKey::FirstAircraft),
            Some(kind),
        ),
        Domain::Land => {}
    }
}

pub(crate) fn formed(r: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId) {
    let u = w.state().units().get(unit).unwrap();
    if u.formation == MilitaryFormation::Single {
        return;
    }
    let naval = r.unit(u.kind).domain == Domain::Sea;
    super::record_event(
        r,
        w,
        u.owner,
        Moment::First(MomentKey::Formation {
            naval,
            rank: u.formation,
        }),
        Some(u.kind),
    );
}

/// Combat results retain the original defender's rank after it has
/// been removed or converted. Commander range uses the attacker's
/// location at OnCombatOccurred, after any melee advance.
pub(crate) struct Victory(Option<Moment>);

impl Victory {
    pub(crate) fn new(attacker: &crate::state::Unit, defender: &crate::state::Unit) -> Self {
        Self(
            if u16::from(attacker.level) + 2 <= u16::from(defender.level) {
                Some(Moment::DefeatedVeteran)
            } else if (attacker.formation as u8) < (defender.formation as u8) {
                Some(Moment::DefeatedFormation)
            } else {
                None
            },
        )
    }

    pub(crate) fn record(self, r: &CompiledRules, w: &mut WorldMut<'_>, attacker: UnitId) {
        let s = w.state();
        let Some(a) = s.units().get(attacker) else {
            return;
        };
        let owner = a.owner;
        // XP2 selects a single award. The aura enables a search of all
        // uncredited commanders of the same class within two tiles.
        if crate::progression::great_people::military::commanded(r, s, a, a.plot) {
            let class = if r.unit(a.kind).domain == Domain::Sea {
                GreatPersonClass::Admiral
            } else {
                GreatPersonClass::General
            };
            // XP2 keeps the first equal-distance candidate in the owner's
            // recycled unit slots. Recruitment order can differ after losses.
            let nearest = s
                .players()
                .get(owner)
                .unwrap()
                .units_in_slot_order()
                .filter_map(|id| {
                    let candidate = s.units().get(id)?;
                    if !r.unit(candidate.kind).great_person {
                        return None;
                    }
                    let distance = s.board().geometry().distance(a.plot, candidate.plot);
                    if distance > 2 {
                        return None;
                    }
                    let individual = s.great_people().individual(id)?;
                    if individual.definition()?.class != class {
                        return None;
                    }
                    let key = MomentKey::CommanderVictory(individual);
                    (!s.history().contains(&(owner, key))).then_some((distance, key))
                })
                .min_by_key(|&(distance, _)| distance);
            if let Some((_, key)) = nearest {
                record(r, w, owner, Moment::First(key));
                return;
            }
        }
        if let Some(moment) = self.0 {
            record(r, w, owner, moment);
        }
    }
}
