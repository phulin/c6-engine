//! Live tactical assignments. Tribe rosters are borrowed directly from
//! the current player view. Only independent minor orders are saved.
use super::{NpcOperation, RaidPhase};
use c6_core::{CityId, PlotId, TribeId, UnitId};
use c6_sim::state::{PlayerKind, Tribe};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TacticalOrder<'a> {
    EscortCaptive {
        captor: UnitId,
        civilian: UnitId,
    },
    Scout {
        tribe: TribeId,
        unit: UnitId,
        camp: PlotId,
        report: Option<(CityId, PlotId)>,
    },
    RaidCity {
        tribe: TribeId,
        sequence: u64,
        target_city: CityId,
        target_plot: PlotId,
        phase: RaidPhase,
        units: &'a [UnitId],
    },
    DefendHome {
        tribe: Option<TribeId>,
        home_plot: PlotId,
    },
    Garrison {
        home_plot: PlotId,
    },
    Relief {
        home_plot: PlotId,
        threat: PlotId,
    },
    CityAssault(&'a super::AssaultForce),
    FreeCityAssault {
        incident: u64,
        rally: PlotId,
        home_city: CityId,
        target_city: CityId,
        target_plot: PlotId,
        at_target: bool,
        units: &'a [UnitId],
    },
}
use TacticalOrder::*;

/// A queued action is valid only for the objective that requested it.
/// Retain this key, never a roster index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Mission {
    Tribe(TribeId, CityId, RaidPhase, u64),
    Assault(
        CityId,
        c6_core::PlayerId,
        CityId,
        super::AssaultStage,
        usize,
    ),
    FreeCity(u64, CityId, CityId, bool),
    Patrol(Option<TribeId>, PlotId),
    Garrison(PlotId),
    Relief(PlotId, PlotId),
    Courier(TribeId, CityId),
    Explore(TribeId),
    Escort(UnitId, UnitId),
}

impl<'a> TacticalOrder<'a> {
    pub(super) fn key(&self) -> Option<Mission> {
        match *self {
            CityAssault(f) => Some(Mission::Assault(
                f.home,
                f.proposal.enemy,
                f.proposal.target,
                f.stage,
                f.slot,
            )),
            EscortCaptive { captor, civilian } => Some(Mission::Escort(captor, civilian)),
            RaidCity {
                tribe,
                target_city,
                sequence,
                phase,
                ..
            } => Some(Mission::Tribe(tribe, target_city, phase, sequence)),
            FreeCityAssault {
                incident,
                home_city,
                target_city,
                at_target,
                ..
            } => Some(Mission::FreeCity(
                incident,
                home_city,
                target_city,
                at_target,
            )),
            DefendHome { tribe, home_plot } => Some(Mission::Patrol(tribe, home_plot)),
            Scout { tribe, report, .. } => {
                Some(report.map_or(Mission::Explore(tribe), |(city, _)| {
                    Mission::Courier(tribe, city)
                }))
            }
            Garrison { home_plot } => Some(Mission::Garrison(home_plot)),
            Relief { home_plot, threat } => Some(Mission::Relief(home_plot, threat)),
        }
    }
    fn allocated(op: &'a NpcOperation) -> Self {
        match op {
            NpcOperation::DefendHome { home_plot, .. } => DefendHome {
                tribe: None,
                home_plot: *home_plot,
            },
            NpcOperation::Garrison { home_plot, .. } => Garrison {
                home_plot: *home_plot,
            },
            NpcOperation::Relief {
                home_plot, threat, ..
            } => Relief {
                home_plot: *home_plot,
                threat: *threat,
            },
            NpcOperation::Assault(f) => CityAssault(f),
            NpcOperation::FreeCityAssault {
                incident,
                rally,
                home_city,
                target_city,
                target_plot,
                units,
                at_target,
                ..
            } => FreeCityAssault {
                incident: *incident,
                rally: *rally,
                at_target: *at_target,
                home_city: *home_city,
                target_city: *target_city,
                target_plot: *target_plot,
                units,
            },
        }
    }
    fn expedition(tribe: TribeId, t: &'a Tribe, v: &PlayerView<'_>) -> Option<Self> {
        let e = t.expedition.as_ref()?;
        (!e.members.is_empty()).then_some(RaidCity {
            tribe,
            sequence: t.expedition_sequence,
            target_city: e.target.city,
            target_plot: e.target.plot,
            phase: RaidPhase::current(t, e, v),
            units: &e.members,
        })
    }

    /// Read the authoritative role for an owned unit. A camp that was
    /// founded again at the same location cannot adopt the old tribe.
    pub fn for_unit(v: &PlayerView<'a>, ops: &'a [NpcOperation], id: UnitId) -> Option<Self> {
        let u = v.own_unit(id)?;
        if v.player().kind != PlayerKind::Barbarian {
            return ops
                .iter()
                .find(|op| op.members().contains(&id))
                .map(Self::allocated);
        }
        // A report has priority three. A locked assault has four.
        // Equal-priority triggers retain their original allocation order.
        let capture = v
            .own_barbarian_captures()
            .find(|e| e.captor == id || e.civilian == id);
        if let Some(tribe) = u.tribe
            && let Some(t) = v.own_tribe(tribe)
        {
            let reporting = t.scout == id && t.report.is_some();
            if let Some(e) = &t.expedition
                && e.members.contains(&id)
                && (e.assault
                    || (!reporting || t.expedition_sequence < t.report_sequence)
                        && capture.is_none_or(|c| t.expedition_sequence < c.sequence))
            {
                return Self::expedition(tribe, t, v);
            }
            if reporting && capture.is_none_or(|c| t.report_sequence < c.sequence) {
                return Some(Scout {
                    tribe,
                    unit: id,
                    camp: t.camp,
                    report: t.report.map(|r| (r.city, r.plot)),
                });
            }
        }
        if let Some(e) = capture {
            return Some(EscortCaptive {
                captor: e.captor,
                civilian: e.civilian,
            });
        }
        let Some(tribe) = u.tribe else {
            // Unaffiliated sentries defend the site they occupy.
            return (v.rules().unit(u.kind).is_combat() && v.own_camps().any(|p| p == u.plot))
                .then_some(DefendHome {
                    tribe: None,
                    home_plot: u.plot,
                });
        };
        let t = v.own_tribe(tribe)?;
        if v.rules().unit(u.kind).flags.explorer
            && t.explorers.contains(&id)
            && (t.alive || t.rampage_target.is_none())
        {
            return Some(Scout {
                tribe,
                unit: id,
                camp: t.camp,
                report: t.report.filter(|_| t.scout == id).map(|r| (r.city, r.plot)),
            });
        }
        t.alive.then_some(DefendHome {
            tribe: Some(tribe),
            home_plot: t.camp,
        })
    }

    /// Resolve the saved assignment, including current phase and target,
    /// without enumerating unrelated camps for each deployment task.
    pub(super) fn for_mission(
        v: &PlayerView<'a>,
        ops: &'a [NpcOperation],
        mission: Mission,
    ) -> Option<Self> {
        match mission {
            Mission::Assault(..) | Mission::FreeCity(..) => ops
                .iter()
                .map(Self::allocated)
                .find(|o| o.key() == Some(mission)),
            Mission::Tribe(id, ..) => Self::expedition(id, v.own_tribe(id)?, v)
                .filter(|order| order.key() == Some(mission)),
            _ => None,
        }
    }

    pub(super) fn groups(
        v: &'a PlayerView<'_>,
        ops: &'a [NpcOperation],
    ) -> impl DoubleEndedIterator<Item = Self> + 'a {
        v.own_tribes()
            .filter_map(move |(id, t)| Self::expedition(id, t, v))
            .chain(
                ops.iter()
                    .filter(|o| {
                        matches!(
                            o,
                            NpcOperation::FreeCityAssault { .. } | NpcOperation::Assault(_)
                        )
                    })
                    .map(Self::allocated),
            )
    }
}
