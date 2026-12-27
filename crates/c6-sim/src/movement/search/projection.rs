//! Movement flag 0x1000. A projected obstruction can be crossed only
//! after this activation. Keep real terrain costs, borders and control.
use super::*;
use crate::movement::StepCost;

#[derive(Clone, Copy)]
pub(super) struct Projection<'a> {
    pub origin: PlotId,
    pub future: bool,
    pub visible: &'a c6_core::BitSet,
}
impl Projection<'_> {
    pub fn step<const SOLO: bool>(
        &self,
        q: &Query<'_>,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
        dir: usize,
        embarked: bool,
    ) -> Option<(StepCost, bool)> {
        let ordinary = || {
            q.nav
                .step::<SOLO>(profile, from, to, dir, embarked)
                .map(|step| (step, false))
        };
        if to == self.origin {
            return None;
        }
        if !self.visible.contains(to.index()) {
            return ordinary();
        }
        let mut edge = q.nav.edge(from, to, dir);
        let district = edge.guarded == Some(true);
        if !district && !edge.occupants.enemy(profile.formations) {
            return ordinary();
        }
        // IsValidLocation with ALLOW_ATTACK still rejects a ranged-
        // dominant member at a defensible site and embarked duels.
        if !self.future
            || !profile.moving_members().any(|m| m.projects_attack)
            || profile.moving_members().any(|m| {
                district && m.ranged_dominant
                    || m.started_embarked && edge.occupants.embarked_defender
            })
        {
            return None;
        }
        // The origin's formation is excluded from its own stack count.
        if from != self.origin
            && edge.occupants.defender(profile.formations)
            && q.geom.distance(self.origin, to) == 1
            && q.nav.conflict(profile, from)
        {
            return None;
        }
        edge.guarded = None;
        edge.occupants.without_enemy();
        let mut step = profile.step(edge, embarked)?;
        step.triggers_zoc = q.nav.in_control_zone(profile, to, step.next_embarked);
        Some((step, true))
    }
}
