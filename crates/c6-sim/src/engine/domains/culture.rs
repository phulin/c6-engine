use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::progression;
use c6_core::{PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CultureOrder {
    CreatePark {
        naturalist: UnitId,
        north: PlotId,
    },
    NameBand {
        unit: UnitId,
        name: String,
    },
    PerformConcert {
        unit: UnitId,
        target: Option<PlotId>,
    },
    ExtractArtifact {
        unit: UnitId,
    },
    ChooseArtifactPlayer {
        player: PlayerId,
    },
}

impl Dispatch<'_> {
    pub(in crate::engine) fn culture(self, command: &CultureOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let s = self.state();

        match *command {
            CultureOrder::NameBand { unit, ref name } => {
                if !progression::concerts::can_name(s, actor, unit) {
                    return Err("cannot name this band".into());
                }
                if let Some(w) = &mut self.world() {
                    w.name_band(actor, unit, name.clone());
                }
                Ok(())
            }
            CultureOrder::ChooseArtifactPlayer { player } => {
                if progression::archaeology::pending(s, actor).is_none() {
                    return Err("no pending excavation".into());
                }
                if let Some(w) = &mut self.world() {
                    progression::archaeology::choose(w, actor, player);
                }
                Ok(())
            }
            CultureOrder::PerformConcert { unit, target } => {
                if let Some(plot) = target
                    && !s.units().get(unit).is_some_and(|u| u.plot == plot)
                {
                    return Err("band away from concert site".into());
                }
                let plan =
                    progression::concerts::prepare(s, actor, unit).ok_or("concert unavailable")?;
                if let Some(w) = &mut self.world() {
                    progression::concerts::apply(w, plan);
                }
                Ok(())
            }
            CultureOrder::ExtractArtifact { unit } => {
                let site = crate::progression::archaeology::extractable(s, actor, unit)
                    .ok_or("cannot excavate this site")?;
                if let Some(w) = &mut self.world() {
                    progression::archaeology::extract(w, actor, unit, site);
                }
                Ok(())
            }
            CultureOrder::CreatePark { naturalist, north } => {
                let site = progression::parks::prepare(s, actor, naturalist, north)
                    .ok_or("invalid park")?;
                if let Some(w) = &mut self.world() {
                    progression::parks::apply(w, actor, naturalist, site);
                }
                Ok(())
            }
        }
    }
}
