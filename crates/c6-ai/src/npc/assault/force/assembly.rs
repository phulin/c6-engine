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
        crate::npc::staging::position(
            v,
            &self.units,
            &mut self.detached,
            previous,
            !self.proposal.operation.siege(),
            2,
            [
                (Domain::Land, Some(self.land_rally)),
                (Domain::Sea, self.naval_rally),
            ],
            march.map(|a| (a, self.proposal.plot)),
        )
    }
}
