use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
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

impl Dispatch<'_> {
    pub(in crate::engine) fn culture(self, command: &CultureOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        match *command {
            CultureOrder::NameBand { unit, ref name } => {
                if !progression::concerts::can_name(r, s, actor, unit) || name.trim().is_empty() {
                    return Err("cannot name this band".into());
                }
                if let Some(w) = &mut self.world() {
                    w.name_band(actor, unit, name.clone());
                }
                Ok(())
            }
            CultureOrder::ChooseArtifactPlayer { player } => {
                if !crate::progression::archaeology::choices(s, actor).any(|id| id == player) {
                    return Err("invalid artifact origin".into());
                }
                if let Some(w) = &mut self.world() {
                    progression::archaeology::choose(w, actor, player);
                }
                Ok(())
            }
            CultureOrder::PerformConcert { unit } => {
                let plan = progression::concerts::prepare(r, s, actor, unit)
                    .ok_or("concert unavailable")?;
                if let Some(w) = &mut self.world() {
                    progression::concerts::apply(w, plan);
                }
                Ok(())
            }
            CultureOrder::ExtractArtifact { unit } => {
                let site = crate::progression::archaeology::extractable(r, s, actor, unit)
                    .ok_or("cannot excavate this site")?;
                if let Some(w) = &mut self.world() {
                    progression::archaeology::extract(w, actor, unit, site);
                }
                Ok(())
            }
            CultureOrder::CreatePark { naturalist, north } => {
                let site = progression::parks::prepare(r, s, actor, naturalist, north)
                    .ok_or("invalid park")?;
                if let Some(w) = &mut self.world() {
                    progression::parks::apply(w, actor, naturalist, site);
                }
                Ok(())
            }
        }
    }
}
