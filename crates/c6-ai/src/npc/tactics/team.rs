//! OperationTeam's contact radius and Operation Attack Units' target
//! radius are separate tests. Only the latter uses remaining movement.
use super::*;
use c6_core::{CityId, TribeId};

/// An operation retains its team through the approach, fighting and return
/// phases. A later operation at the same camp starts with new recruits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Team {
    Tribe(TribeId, CityId),
    Independent(CityId, CityId),
}

impl Team {
    fn of(order: &TacticalOrder<'_>) -> Option<Self> {
        match *order {
            RaidCity {
                tribe, target_city, ..
            } => Some(Self::Tribe(tribe, target_city)),
            FreeCityAssault {
                home_city,
                target_city,
                ..
            } => Some(Self::Independent(home_city, target_city)),
            _ => None,
        }
    }
}

/// Military::UpdateOps records contacts and threatened members before
/// executing orders. A subsequent move changes neither assessment.
/// New recruits bypass the contact gate and have no prior exposure.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct BattleLines {
    quiet: Vec<Team>,
    endangered: Vec<(TribeId, UnitId)>,
}

impl BattleLines {
    pub(super) fn engaged(&self, order: &TacticalOrder<'_>) -> bool {
        Team::of(order).is_none_or(|team| !self.quiet.contains(&team))
    }
    pub(super) fn escort_endangered(&self, unit: UnitId) -> bool {
        self.endangered(TribeId::NONE, unit)
    }
    pub(super) fn endangered(&self, tribe: TribeId, unit: UnitId) -> bool {
        self.endangered.contains(&(tribe, unit))
    }
}

impl MinorSeat {
    /// Targets::WarStarted can also trigger WarUpdateOps during a turn.
    /// Both operation owners here are always hostile. Meeting another
    /// player does not declare war or start a new operation assessment.
    pub(in crate::npc) fn find_battle_lines(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) {
        let lines = &mut self.activation.battle;
        let mut queries = None;
        for order in TacticalOrder::groups(v, &self.operations) {
            let Some(team) = Team::of(&order) else {
                continue;
            };
            let members = match order {
                RaidCity { tribe, units, .. }
                    if v.own_tribe(tribe)
                        .is_some_and(|t| t.last_recruit != Some(v.turn())) =>
                {
                    units
                }
                FreeCityAssault {
                    home_city, units, ..
                } if v
                    .own_city(home_city)
                    .and_then(|c| c.identity.independent.as_deref())
                    .and_then(|f| f.retaliation.as_ref())
                    .is_some_and(|r| r.members.is_some()) =>
                {
                    units
                }
                _ => continue,
            };
            targets.observe(v);
            let mut contact = false;
            for u in members.iter().filter_map(|&id| v.own_unit(id)) {
                if matches!(
                    TacticalOrder::for_unit(v, &self.operations, u.id),
                    Some(Scout { .. })
                ) || !in_area(v, targets, u)
                {
                    continue;
                }
                contact = true;
                let Team::Tribe(tribe, _) = team else { break };
                if v.rules().unit(u.kind).bombard == 0
                    && protection::endangered(
                        v,
                        targets,
                        u,
                        queries.get_or_insert_with(|| {
                            v.spatial_queries_with_scratch(std::mem::take(scratch))
                        }),
                    )
                {
                    lines.endangered.push((tribe, u.id));
                }
            }
            if !contact {
                lines.quiet.push(team);
            }
        }
        // A captive escort belongs to the pair independently of its
        // tribe. Newly stolen civilians join after this assessment.
        for event in v.own_barbarian_captures() {
            let Some(guard) = v.own_unit(event.captor) else {
                continue;
            };
            if !v
                .formation_members(guard.id)
                .is_some_and(|mut ids| ids.any(|id| id == event.civilian))
                || v.rules().unit(guard.kind).domain != Domain::Land
                || v.rules().unit(guard.kind).bombard > 0
            {
                continue;
            }
            targets.observe(v);
            if in_area(v, targets, guard)
                && protection::endangered(
                    v,
                    targets,
                    guard,
                    queries.get_or_insert_with(|| {
                        v.spatial_queries_with_scratch(std::mem::take(scratch))
                    }),
                )
            {
                lines.endangered.push((TribeId::NONE, guard.id));
            }
        }
        if let Some(q) = queries {
            *scratch = q.into_scratch(None);
        }
    }
}

pub(super) fn horizon(v: &PlayerView<'_>, u: &Unit) -> u32 {
    2 * v.base_moves(u.id).expect("own operation member")
}

pub(super) fn in_area(v: &PlayerView<'_>, targets: &Targets, u: &Unit) -> bool {
    let radius = horizon(v, u);
    if targets.enemies.iter().any(|e| {
        if v.distance(u.plot, e.plot) > radius {
            return false;
        }
        let d = v.rules().unit(e.kind);
        d.on_primary_layer()
            && if d.is_combat() {
                v.visible_target(AttackMode::Melee, e.plot) == Some(CombatTarget::Unit(e.id))
            } else {
                targets.single_primary_target(v, e)
            }
    }) {
        return true;
    }
    v.plots_within(u.plot, radius).any(|(p, _)| {
        if !v.is_visible(p) {
            return false;
        }
        let Some(m) = v.remembered_plot(p) else {
            return false;
        };
        if m.district_kind.is_none() || !m.owner().is_some_and(|owner| v.is_at_war(owner)) {
            return false;
        }
        let d = v.rules().district(m.district_kind);
        d.defensible && m.navigation & c6_state::RememberedPlot::NO_GARRISON == 0
            || d.specialty && m.navigation & c6_state::RememberedPlot::DISTRICT_ACTIVE != 0
    })
}

/// The XP2 Raid City, Barbarian City Attack and Free Cities Assault rows
/// all set Nearby. It takes precedence even when Along March is also set.
pub(super) fn nearby(v: &PlayerView<'_>, units: &[UnitId], target: PlotId) -> bool {
    units.iter().filter_map(|&id| v.own_unit(id)).any(|member| {
        attacks::assault_fighter(v, member)
            && v.distance(member.plot, target) <= (member.movement.q8() / 256).max(2)
    })
}
