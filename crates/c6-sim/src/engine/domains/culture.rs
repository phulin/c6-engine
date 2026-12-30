use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, Simulator};
use crate::progression;
use c6_core::{PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CultureOrder {
    CreatePark { naturalist: UnitId, north: PlotId },
    NameBand { unit: UnitId, name: String },
    PerformConcert { unit: UnitId },
    ExtractArtifact { unit: UnitId },
    ChooseArtifactPlayer { player: PlayerId },
}

impl Simulator {
    pub(super) fn name_unit(&mut self, actor: PlayerId, unit: UnitId, name: String) {
        let kind = self.state.units().get(unit).unwrap().kind;
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        if self.rules.unit(kind).promotion_class == c6_rules::UnitClass::RockBand {
            w.player_mut(actor)
                .unwrap()
                .tourism_mut()
                .bands
                .push(crate::state::works::Band {
                    unit,
                    name,
                    level: 1,
                    sales: 0,
                    max_level: false,
                    max_promotions: false,
                    played: Vec::new(),
                });
        } else {
            w.name_veteran(unit, name);
        }
    }
}

impl Dispatch<'_> {
    pub(in crate::engine) fn culture(
        self,
        actor: PlayerId,
        command: &CultureOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        match *command {
            CultureOrder::NameBand { unit, ref name } => {
                if !progression::concerts::can_name(r, s, actor, unit) || name.trim().is_empty() {
                    return Err("cannot name this band".into());
                }
                self.apply(|sim, _| sim.name_unit(actor, unit, name.clone()))
            }
            CultureOrder::ChooseArtifactPlayer { player } => {
                if !crate::progression::archaeology::choices(s, actor).any(|id| id == player) {
                    return Err("invalid artifact origin".into());
                }
                self.edit(|r, w, events| {
                    progression::archaeology::choose(r, w, actor, player, events);
                })
            }
            CultureOrder::PerformConcert { unit } => {
                let plan = progression::concerts::prepare(r, s, actor, unit)
                    .ok_or("concert unavailable")?;
                self.edit(|r, w, events| {
                    events.push(progression::concerts::apply(r, w, plan));
                })
            }
            CultureOrder::ExtractArtifact { unit } => {
                let site = crate::progression::archaeology::extractable(r, s, actor, unit)
                    .ok_or("cannot excavate this site")?;
                self.edit(|r, w, events| {
                    progression::archaeology::extract(r, w, actor, unit, site, events);
                })
            }
            CultureOrder::CreatePark { naturalist, north } => {
                let site = progression::parks::prepare(r, s, actor, naturalist, north)
                    .ok_or("invalid park")?;
                self.edit(|r, w, _| {
                    progression::parks::apply(r, w, actor, naturalist, site);
                })
            }
        }
    }
}
