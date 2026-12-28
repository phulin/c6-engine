//! Gathering Storm's Ancient random agenda assignment. The two supported
//! historical agendas have no preferred rows or leader-list weights.
use crate::Leader;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoricalAgenda {
    OptimusPrinceps,
    WonderObsessed,
}

impl Leader {
    pub const fn historical_agenda(self) -> Option<HistoricalAgenda> {
        match self {
            Self::Trajan => Some(HistoricalAgenda::OptimusPrinceps),
            Self::QinShiHuang => Some(HistoricalAgenda::WonderObsessed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpeningAgenda {
    CityStateProtector,
    Civilized,
    Devout,
    Explorer,
    Pillager,
    Exploitative,
    FunLoving,
    GreatPersonAdvocate,
    Industrialist,
    MoneyGrubber,
    Paranoid,
    Populous,
    StandingArmy,
    WonderAdvocate,
    CityStateAlly,
    Gossip,
    Sycophant,
    Sympathizer,
    Expansionist,
    GreatWhiteFleet,
}

impl OpeningAgenda {
    // RandomAgendaInEra and AgendaTag properties each order the joined
    // target rows by rowid. EARLY_ERA_ONLY precedes ANY_ERA. Neither
    // capped agenda (Darwinist, Nuke Lover) belongs to these tags.
    pub const ANCIENT: [Self; 20] = [
        Self::CityStateProtector,
        Self::Civilized,
        Self::Devout,
        Self::Explorer,
        Self::Pillager,
        Self::Exploitative,
        Self::FunLoving,
        Self::GreatPersonAdvocate,
        Self::Industrialist,
        Self::MoneyGrubber,
        Self::Paranoid,
        Self::Populous,
        Self::StandingArmy,
        Self::WonderAdvocate,
        Self::CityStateAlly,
        Self::Gossip,
        Self::Sycophant,
        Self::Sympathizer,
        Self::Expansionist,
        Self::GreatWhiteFleet,
    ];

    pub const fn allowed(self, history: HistoricalAgenda) -> bool {
        !matches!(
            (history, self),
            (HistoricalAgenda::OptimusPrinceps, Self::Expansionist)
                | (HistoricalAgenda::WonderObsessed, Self::WonderAdvocate)
        )
    }
}
