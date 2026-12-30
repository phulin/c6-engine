//! Public actions, reports and internal plans.
use super::{
    CityOrder, CombatOrder, CultureOrder, DiplomacyOrder, MovementOrder, ProgressionOrder,
    RaidOrder, ReligionOrder, UnitOrder,
};
use crate::combat::CombatError;
use crate::movement::MoveError;
use crate::state::ProductionItem;
use c6_core::{CityId, CivicKind, PlayerId, PlotId, UnitId};
use serde::{Deserialize, Serialize};

impl Command {
    /// The stock request builder defaults to replacement. Only operations
    /// pass through this path. Unit commands such as renaming and promoting
    /// have their own interruption rules.
    pub(super) fn operation_issuer(&self) -> Option<UnitId> {
        use crate::combat::{
            air::Order as Air,
            weapons::{Launcher, Strike},
        };
        use {
            CombatOrder as C, CultureOrder as K, MovementOrder as M, ReligionOrder as R,
            UnitOrder as U,
        };
        Some(match *self {
            Self::Movement(
                M::MoveTo { unit, .. }
                | M::AttackMove { unit, .. }
                | M::MoveVia { unit, .. }
                | M::MoveToUnit { unit, .. }
                | M::WaitFor { unit, .. }
                | M::AutomateExplore { unit }
                | M::Sleep { unit }
                | M::Alert { unit }
                | M::RestRepair { unit }
                | M::FortifyUnit { unit }
                | M::FortifyUntilHealed { unit }
                | M::SkipUnit { unit },
            ) => unit,
            Self::Unit(
                U::RepairRoute { unit }
                | U::BuildRoute { engineer: unit }
                | U::BuildTunnel { engineer: unit, .. }
                | U::BuilderAction { builder: unit, .. }
                | U::ImproveTile { builder: unit, .. }
                | U::ImproveAdjacent { builder: unit, .. }
                | U::EstablishTradeRoute { trader: unit, .. }
                | U::FoundCity { settler: unit, .. },
            ) => unit,
            Self::Religion(
                R::ConvertBarbarians { unit }
                | R::ReligiousHeal { unit }
                | R::SpreadReligion { unit }
                | R::LaunchInquisition { apostle: unit }
                | R::Evangelize { apostle: unit }
                | R::EvangelizeBelief { apostle: unit, .. }
                | R::RemoveHeresy { inquisitor: unit }
                | R::ActivateProphet { prophet: unit }
                | R::FoundReligionAs { prophet: unit, .. }
                | R::FoundReligion { prophet: unit, .. },
            ) => unit,
            Self::Culture(
                K::CreatePark {
                    naturalist: unit, ..
                }
                | K::PerformConcert { unit }
                | K::ExtractArtifact { unit },
            ) => unit,
            Self::Combat(
                C::RangeAttack { attacker: unit, .. }
                | C::AirAttack { attacker: unit, .. }
                | C::RaidClan { unit }
                | C::DisperseClan { unit }
                | C::Pillage { unit }
                | C::PillageRoute { unit }
                | C::CoastalRaid { unit, .. },
            ) => unit,
            Self::Launch(Strike {
                launcher: Launcher::Unit(unit),
                ..
            }) => unit,
            Self::Air(Air::Rebase { unit, .. } | Air::Patrol { unit, .. }) => unit,
            _ => return None,
        })
    }
}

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
    FinishPolicyReview,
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

/// Unfiltered outcomes for opt-in replay diagnostics. Never returned by ordinary commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observation {
    Disaster(crate::state::disasters::Occurrence),
    CityRebelled {
        city: CityId,
        previous_owner: PlayerId,
        new_owner: PlayerId,
    },
    CombatResolved {
        attacker: UnitId,
        target_plot: PlotId,
        outcome: crate::combat::CombatOutcome,
    },
    ProductionCompleted {
        city: CityId,
        item: ProductionItem,
    },
    CivicCompleted {
        player: PlayerId,
        civic: CivicKind,
    },
    WarDeclared {
        aggressor: PlayerId,
        target: PlayerId,
    },
    PeaceMade {
        a: PlayerId,
        b: PlayerId,
    },
    UnitUpgraded {
        previous: UnitId,
        replacement: UnitId,
    },
    /// Activation credit including carried production and item multipliers.
    /// Both amounts are in 1/6400 production. Progress includes this
    /// credit before a completion clears the account and caps overflow.
    ProductionCredited {
        city: CityId,
        item: ProductionItem,
        added: i64,
        progress: i64,
        cost_hundredths: i32,
    },
}
