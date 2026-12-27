use super::{AttackMode, PlayerKind, PlayerView};
use c6_sim::movement::ObservedStop;
use c6_state::ExpeditionProgress;

/// Relation between a known stop and this member's current operational point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeploymentRegion {
    Same,
    Distinct,
    Unassigned,
}

impl PlayerView<'_> {
    /// Limited to legal observed stops in the deployment envelope of a
    /// living member. Neither an arbitrary anchor nor a region ID is exposed.
    pub fn deployment_region(&self, stop: ObservedStop<'_>) -> Option<DeploymentRegion> {
        let (id, plot) = stop.validated(self.state, self.actor)?;
        let unit = self.own_unit(id)?;
        if unit.movement.is_zero() || unit.hp <= 0 {
            return None;
        }
        let (anchor, envelope) = match self.player.kind {
            PlayerKind::Barbarian => {
                let t = self.own_tribe(unit.tribe?)?;
                let e = t.expedition.as_ref()?;
                if !t.alive || t.scout == id && t.report.is_some() || !e.members.contains(&id) {
                    return None;
                }
                match e.progress {
                    ExpeditionProgress::Recruited if e.assault => (t.camp, 2),
                    ExpeditionProgress::Returning => (t.camp, 4),
                    ExpeditionProgress::AtTarget { .. }
                        if t.raid_return_due(self.turn(), self.game_speed()) =>
                    {
                        (t.camp, 4)
                    }
                    ExpeditionProgress::AtTarget { .. } if !e.assault => (e.target.plot, 1),
                    ExpeditionProgress::Recruited => (e.target.plot, 0),
                    _ => (e.target.plot, 2),
                }
            }
            PlayerKind::FreeCities => {
                let home = self.owned_cities().find_map(|(_, c)| {
                    let raid = c.identity.independent.as_ref()?.retaliation.as_ref()?;
                    raid.members.as_ref()?.contains(&id).then_some(c.plot)
                })?;
                (home, 2)
            }
            _ => return None,
        };
        if anchor == plot || anchor.index() >= self.plot_count() || !self.is_discovered(anchor) {
            return None;
        }
        let radius = if unit.escort.is_some() {
            1
        } else {
            [AttackMode::Ranged, AttackMode::Bombard]
                .into_iter()
                .find_map(|mode| self.attack_range(id, mode))
                .unwrap_or(0)
                .min(envelope)
                .max(1)
        };
        if self.distance(plot, anchor) > radius {
            return None;
        }
        let regions = self.state.board().camp_regions();
        Some(
            match (
                regions.get(anchor.index()).copied().unwrap_or(0),
                regions.get(plot.index()).copied().unwrap_or(0),
            ) {
                (0, _) | (_, 0) => DeploymentRegion::Unassigned,
                (a, b) if a == b => DeploymentRegion::Same,
                _ => DeploymentRegion::Distinct,
            },
        )
    }
}
