//! Recruit Units submits an unrestricted city request. Only the city
//! that actually starts it subscribes to unit completion for that tree.
use super::*;
use crate::npc::{MinorSeat, NpcOperation};
use c6_core::UnitId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Request {
    pub(in crate::npc) slot: usize,
    pub(in crate::npc) kind: UnitKind,
    pub(in crate::npc) bid: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Training {
    pub(super) city: CityId,
    pub(super) request: Request,
    pub(super) value: i32,
    after: Option<UnitId>,
}

impl Contracts {
    pub(in crate::npc) fn working(&self, slot: usize, kind: UnitKind) -> bool {
        self.training
            .iter()
            .any(|t| t.request.slot == slot && t.request.kind == kind)
    }

    pub(in crate::npc) fn start_training(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        request: Request,
        value: i32,
    ) {
        self.training.push(Training {
            city,
            request,
            value,
            after: v.player().training_reports.last().map(|r| r.2),
        });
    }
}

impl Request {
    fn belongs_to(self, op: &NpcOperation) -> bool {
        matches!(op, NpcOperation::Assault(f)
            if f.slot == self.slot && f.request == Some(self.kind))
    }
}

impl MinorSeat {
    pub(in crate::npc) fn review_training(&mut self, v: &PlayerView<'_>) {
        self.development
            .assaults
            .retain(|&r| self.operations.iter().any(|op| r.belongs_to(op)));
        self.development.training.retain(|t| {
            let owner = self
                .operations
                .iter_mut()
                .find(|op| t.request.belongs_to(op));
            let Some(NpcOperation::Assault(f)) = owner else {
                return false;
            };
            // Unit IDs are append-only. An earlier completion from the
            // same city, even this turn, predates this subscription.
            if let Some(&(_, _, id)) =
                v.player()
                    .training_reports
                    .iter()
                    .find(|&&(city, kind, id)| {
                        city == t.city
                            && kind == t.request.kind
                            && t.after.is_none_or(|old| id > old)
                    })
            {
                if v.own_unit(id).is_some() && !f.units.contains(&id) {
                    f.units.push(id);
                }
                f.request = None;
                self.development.assaults.retain(|r| r.slot != f.slot);
                return false;
            }
            v.own_city(t.city)
                .and_then(|c| c.active_order())
                .and_then(|o| o.item.unit())
                == Some(t.request.kind)
        });
    }
}
