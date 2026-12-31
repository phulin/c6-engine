//! Public actions and obligations.
use super::{
    CityOrder, CombatOrder, CultureOrder, DiplomacyOrder, MovementOrder, ProgressionOrder,
    RaidOrder, ReligionOrder, UnitOrder,
};
use crate::combat::CombatError;
use crate::movement::MoveError;
use c6_core::{CityId, PlayerId, UnitId};
use serde::{Deserialize, Serialize};

/// Player and NPC actions share the same validation and execution path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Movement(MovementOrder),
    Combat(CombatOrder),
    Unit(UnitOrder),
    City(CityOrder),
    Progression(ProgressionOrder),
    Religion(ReligionOrder),
    Culture(CultureOrder),
    Diplomacy(DiplomacyOrder),
    Raid(RaidOrder),
    GreatPerson(crate::progression::great_people::Order),
    Launch(crate::combat::weapons::Strike),
    Air(crate::combat::air::Order),
    Espionage(crate::espionage::Order),
    GreatWork(crate::progression::works::Order),
    /// Convenience action that submits and ends the segment on the last issue.
    Vote(crate::state::congress::Vote),
    Congress(crate::CongressOrder),
    Deal(crate::diplomacy::deals::Order),
    EndTurn,
    OneMoreTurn,
    /// UserForced turn request. Active Congress and combat captures still
    /// have to be resolved in their respective sessions.
    ForceEndTurn,
    ConsiderGovernors,
    ConsiderEnvoys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Obligation {
    AnswerFirstMeeting(PlayerId),
    EscapeSpy(u16),
    Vote(crate::state::congress::Issue),
    SubmitCongress,
    ClaimGreatPerson(c6_rules::great_people::IndividualId),
    ChooseDedication,
    ChoosePantheon,
    ChooseReligion,
    ChooseBelief,
    ResolveCapture(CityId),
    ChooseTech,
    ChooseCivic,
    ConsiderGovernment,
    ChoosePolicies,
    ChooseProduction(CityId),
    ChooseArtifactPlayer(UnitId),
    /// This pair must finish its session before either participant ends
    /// the turn. The responder may be off turn.
    DiplomaticSession {
        responder: PlayerId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandError {
    GameFinished,
    NotActivePlayer,
    PlayerEliminated,
    PendingObligation(Obligation),
    Move(String),
    Combat(String),
    Rule(String),
}

impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::Rule(message.into())
    }
}

impl From<MoveError> for CommandError {
    fn from(e: MoveError) -> Self {
        Self::Move(format!("{e:?}"))
    }
}

impl From<CombatError> for CommandError {
    fn from(e: CombatError) -> Self {
        Self::Combat(format!("{e:?}"))
    }
}
