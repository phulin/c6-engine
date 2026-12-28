use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::{CommandError, GameEvent, Simulator};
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

pub(in crate::engine) enum Plan {
    CreatePark(UnitId, c6_state::works::Park),
    NameBand(UnitId, String),
    PerformConcert(crate::progression::concerts::Concert),
    ExtractArtifact(UnitId, c6_state::archaeology::Record),
    ChooseArtifactPlayer(PlayerId),
}

impl Simulator {
    pub(super) fn name_unit(&mut self, actor: PlayerId, unit: UnitId, name: String) {
        let kind = self.state.units().get(unit).unwrap().kind;
        let mut w = self.state.world_mut(&mut self.deltas);
        if self.rules.unit(kind).promotion_class == c6_rules::UnitClass::RockBand {
            w.player_mut(actor)
                .unwrap()
                .tourism_mut()
                .bands
                .push(c6_state::works::Band {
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

    pub(in crate::engine) fn prepare_culture(
        &self,
        actor: PlayerId,
        command: &CultureOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            CultureOrder::NameBand { unit, name } => {
                if !progression::concerts::can_name(&self.rules, &self.state, actor, *unit)
                    || name.trim().is_empty()
                {
                    return Err(CommandError::Rule("cannot name this band".into()));
                }
                Ok(Plan::NameBand(*unit, name.clone()))
            }
            CultureOrder::PerformConcert { unit } => {
                progression::concerts::prepare(&self.rules, &self.state, actor, *unit)
                    .map(Plan::PerformConcert)
                    .ok_or_else(|| CommandError::Rule("concert unavailable".into()))
            }
            CultureOrder::ExtractArtifact { unit } => {
                crate::progression::archaeology::extractable(&self.rules, &self.state, actor, *unit)
                    .map(|site| Plan::ExtractArtifact(*unit, site))
                    .ok_or_else(|| CommandError::Rule("cannot excavate this site".into()))
            }
            CultureOrder::ChooseArtifactPlayer { player } => {
                crate::progression::archaeology::choices(&self.state, actor)
                    .any(|id| id == *player)
                    .then_some(Plan::ChooseArtifactPlayer(*player))
                    .ok_or_else(|| CommandError::Rule("invalid artifact origin".into()))
            }
            CultureOrder::CreatePark { naturalist, north } => {
                progression::parks::prepare(&self.rules, &self.state, actor, *naturalist, *north)
                    .map(|site| Plan::CreatePark(*naturalist, site))
                    .ok_or_else(|| CommandError::Rule("invalid park".into()))
            }
        }
    }

    pub(in crate::engine) fn apply_culture(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::NameBand(unit, name) => self.name_unit(actor, unit, name),
            Plan::PerformConcert(plan) => {
                let mut w = self.state.world_mut(&mut self.deltas);
                events.push(progression::concerts::apply(&self.rules, &mut w, plan));
            }
            Plan::ExtractArtifact(unit, site) => {
                let artifact = crate::progression::archaeology::extract(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    unit,
                    site,
                );
                gossip::notify(
                    &mut self.state.world_mut(&mut self.deltas),
                    Gossip::Artifact(artifact.kind),
                    actor,
                    None,
                );
                events.push(GameEvent::ArtifactExtracted { unit, artifact });
            }
            Plan::ChooseArtifactPlayer(player) => {
                if let Some(work) = crate::progression::archaeology::choose(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    player,
                ) {
                    events.push(GameEvent::ArtifactPlaced { work });
                }
            }
            Plan::CreatePark(unit, site) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::parks::apply(&self.rules, &mut world, actor, unit, site);
            }
        }
    }
}
