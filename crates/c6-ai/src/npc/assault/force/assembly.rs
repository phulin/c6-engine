//! Operation Move checks the first team at the rally. Only the early
//! assault defers verification of new recruits until they join the group.
use super::*;
use crate::npc::Activation;

impl AssaultForce {
    pub(super) fn advance_rallies(&mut self, v: &PlayerView<'_>) {
        use crate::npc::staging::advance;
        let land = advance(
            v,
            self.land_rally,
            self.proposal.plot,
            &self.units,
            Some(Domain::Land),
        );
        if !self.locked() && land != self.land_rally {
            self.detached.clear();
        }
        self.land_rally = land;
        if let Some(p) = self.naval_rally {
            self.naval_rally = Some(advance(
                v,
                p,
                self.proposal.plot,
                &self.units,
                Some(Domain::Sea),
            ));
        }
    }

    pub(in crate::npc::assault) fn rallied(&mut self, v: &PlayerView<'_>, previous: usize) -> bool {
        let goal = self.land_rally;
        let siege = self.proposal.operation.siege();
        let mut ships = Vec::new();
        let mut verifying = Vec::new();
        let mut waiting = Vec::new();
        for (i, &id) in self.units.iter().enumerate() {
            let Some(u) = v.own_unit(id) else { continue };
            let d = v.rules().unit(u.kind);
            if !siege && d.domain == Domain::Sea && (i >= previous || self.detached.contains(&id)) {
                ships.push(u);
            }
            if d.domain != Domain::Land {
                continue;
            }
            if !siege && (i >= previous || self.detached.contains(&id)) {
                waiting.push(u);
            } else if !d.flags.paradrop {
                verifying.push(u);
            }
        }
        // With no established members, promote just the closest recruit.
        // Otherwise recruits already in range can establish the first link.
        let close = |u: &&Unit| v.distance(u.plot, goal) <= 2;
        if verifying.is_empty() {
            if let Some((i, _)) = waiting
                .iter()
                .enumerate()
                .min_by_key(|(_, u)| v.distance(u.plot, goal))
            {
                verifying.push(waiting.remove(i));
            }
        } else if !verifying.iter().any(close) {
            verifying.extend(waiting.iter().copied().filter(close));
            waiting.retain(|u| !close(u));
        }
        let mut linked: Vec<_> = verifying.iter().copied().filter(close).collect();
        let mut i = 0;
        while i < linked.len() {
            let from = linked[i].plot;
            for &u in &verifying {
                if v.distance(from, u.plot) <= 2 && !linked.iter().any(|other| other.id == u.id) {
                    linked.push(u);
                }
            }
            i += 1;
        }
        let recruits = waiting.len();
        self.detached.clear();
        self.detached.extend(
            waiting
                .into_iter()
                .filter(|u| {
                    !linked
                        .iter()
                        .any(|other| v.distance(other.plot, u.plot) <= 2)
                })
                .map(|u| u.id),
        );
        let good = 2 * linked.len() > verifying.len() || self.detached.len() < recruits;
        if let (Some(rally), Some(first)) = (self.naval_rally, ships.first()) {
            let good = v.distance(first.plot, rally) <= 2;
            let nearest = ships
                .iter()
                .min_by_key(|u| v.distance(u.plot, rally))
                .unwrap()
                .id;
            self.detached.extend(
                ships
                    .into_iter()
                    .filter(|u| u.id != nearest && v.distance(u.plot, rally) > 2)
                    .map(|u| u.id),
            );
            return good;
        }
        good
    }

    // Target nodes accept a forecast only from the closest veteran.
    // A nearer reinforcement can satisfy the actual position test, but
    // cannot replace that veteran for Planning::CanReach.
    pub(super) fn arrived(
        &mut self,
        v: &PlayerView<'_>,
        activation: &Activation,
        previous: usize,
    ) -> bool {
        let goal = self.proposal.plot;
        let land = |id: &UnitId| {
            v.own_unit(*id)
                .filter(|u| v.rules().unit(u.kind).domain == Domain::Land)
        };
        let mut nearest: Option<&Unit> = None;
        let mut waiting = Vec::new();
        for (i, &id) in self.units.iter().enumerate() {
            let Some(u) = land(&id) else { continue };
            if i >= previous || self.detached.contains(&id) {
                if v.distance(u.plot, goal) <= 2 {
                    self.detached.clear();
                    return true;
                }
                waiting.push(u);
            } else if !v.rules().unit(u.kind).flags.paradrop
                && nearest
                    .is_none_or(|other| v.distance(u.plot, goal) < v.distance(other.plot, goal))
            {
                nearest = Some(u);
            }
        }
        self.detached.clear();
        if nearest.is_some_and(|u| {
            v.distance(u.plot, goal) <= 2 || activation.approach(v, u, goal, 2).is_some()
        }) {
            return true;
        }
        // No member has reached ring two, so there is no connected
        // group yet. Only the promoted recruit verifies on the next turn.
        if nearest.is_none()
            && let Some((i, _)) = waiting
                .iter()
                .enumerate()
                .min_by_key(|(_, u)| v.distance(u.plot, goal))
        {
            waiting.remove(i);
        }
        self.detached.extend(waiting.iter().map(|u| u.id));
        false
    }
}
