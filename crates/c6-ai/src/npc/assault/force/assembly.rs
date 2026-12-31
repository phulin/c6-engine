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
            self.detached.retain(|&id| {
                v.own_unit(id)
                    .is_some_and(|u| v.rules().unit(u.kind).domain != Domain::Land)
            });
        }
        self.land_rally = land;
        if let Some(p) = self.naval_rally {
            let naval = advance(v, p, self.proposal.plot, &self.units, Some(Domain::Sea));
            if !self.locked() && naval != p {
                self.detached.retain(|&id| {
                    v.own_unit(id)
                        .is_some_and(|u| v.rules().unit(u.kind).domain != Domain::Sea)
                });
            }
            self.naval_rally = Some(naval);
        }
    }

    pub(in crate::npc::assault) fn rallied(&mut self, v: &PlayerView<'_>, previous: usize) -> bool {
        self.position(v, previous, None)
    }

    pub(super) fn arrived(
        &mut self,
        v: &PlayerView<'_>,
        activation: &Activation,
        previous: usize,
    ) -> bool {
        self.position(v, previous, Some(activation))
    }

    // OperationMoveNode visits the land team first. A target can succeed
    // immediately. At a rally the next team can still overwrite GoodPosition.
    fn position(
        &mut self,
        v: &PlayerView<'_>,
        previous: usize,
        march: Option<&Activation>,
    ) -> bool {
        let mut good = false;
        let old = std::mem::take(&mut self.detached);
        for (domain, rally) in [
            (Domain::Land, Some(self.land_rally)),
            (Domain::Sea, self.naval_rally),
        ] {
            let Some(rally) = rally else { continue };
            let goal = if march.is_some() {
                self.proposal.plot
            } else {
                rally
            };
            let distance = |u: &&Unit| v.distance(u.plot, goal);
            let close = |u: &&Unit| distance(u) <= 2;
            let mut verifying = Vec::new();
            let mut waiting = Vec::new();
            for (i, &id) in self.units.iter().enumerate() {
                let Some(u) = v.own_unit(id) else { continue };
                let d = v.rules().unit(u.kind);
                if d.domain != domain {
                    continue;
                }
                if (march.is_some() || !self.proposal.operation.siege())
                    && (i >= previous || old.contains(&id))
                {
                    waiting.push(u);
                } else if !d.flags.paradrop {
                    verifying.push(u);
                }
            }
            verifying.sort_by_key(distance);
            if domain == Domain::Land && !verifying.is_empty() {
                good = close(&verifying[0]);
                if !good {
                    if march.is_some_and(|a| a.approach(v, verifying[0], goal, 2).is_some()) {
                        return true;
                    }
                    verifying.extend(waiting.iter().copied().filter(close));
                    waiting.retain(|u| !close(u));
                    good = verifying.iter().any(close);
                }
            } else if let Some((i, _)) = waiting.iter().enumerate().min_by_key(|(_, u)| distance(u))
            {
                // Append the nearest recruit after sorting the veterans.
                verifying.push(waiting.remove(i));
                good = close(&verifying[0]);
            }
            if march.is_some() && good {
                return true;
            }
            let mut linked: Vec<_> = verifying.iter().copied().filter(close).collect();
            let mut i = 0;
            while i < linked.len() {
                let from = linked[i].plot;
                for &u in &verifying {
                    if v.distance(u.plot, from) <= 2 && !linked.iter().any(|a| a.id == u.id) {
                        linked.push(u);
                    }
                }
                i += 1;
            }
            if domain == Domain::Land {
                good &= 2 * linked.len() > verifying.len();
            }
            // The success override examines the tail after std::remove_if.
            let mut kept = 0;
            for i in 0..waiting.len() {
                if !linked
                    .iter()
                    .any(|a| v.distance(a.plot, waiting[i].plot) <= 2)
                {
                    waiting[kept] = waiting[i];
                    kept += 1;
                }
            }
            good |= waiting[kept..].iter().any(close);
            self.detached.extend(waiting[..kept].iter().map(|u| u.id));
        }
        good
    }
}
