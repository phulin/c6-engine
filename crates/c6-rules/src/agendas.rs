//! Gathering Storm random agendas and static leader preferences.
use crate::Leader;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoricalAgenda {
    OptimusPrinceps,
    WonderObsessed,
    Maat,
}

impl Leader {
    pub const fn historical_agenda(self) -> Option<HistoricalAgenda> {
        match self {
            Self::Ramses => Some(HistoricalAgenda::Maat),
            Self::Trajan => Some(HistoricalAgenda::OptimusPrinceps),
            Self::QinShiHuang => Some(HistoricalAgenda::WonderObsessed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RandomAgenda {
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
    Airpower,
    Cultured,
    Darwinist,
    Environmentalist,
    Ideologue,
    NukeLover,
    Technophile,
    Demagogue,
    DestinationCiv,
    FlatEarther,
    Intolerant,
    Libertarian,
    Turtler,
    Zealot,
}

impl RandomAgenda {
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
                | (
                    HistoricalAgenda::Maat,
                    Self::Exploitative | Self::Environmentalist
                )
                | (HistoricalAgenda::WonderObsessed, Self::WonderAdvocate)
        )
    }
}

impl RandomAgenda {
    /// Nationalism joins LATE_ERA_ONLY before ANY_ERA, each in Agendas row order.
    pub const NATIONALISM: [Self; 29] = {
        use RandomAgenda::*;
        [
            Airpower,
            Cultured,
            Darwinist,
            Environmentalist,
            Ideologue,
            NukeLover,
            Technophile,
            Demagogue,
            DestinationCiv,
            FlatEarther,
            Intolerant,
            Libertarian,
            Turtler,
            Zealot,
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
        ]
    };

    /// The uncapped rows leave the pool after their second assignment.
    pub fn available(self, start: crate::Era, assigned: usize) -> bool {
        if start >= crate::Era::Industrial && matches!(self, Self::Intolerant | Self::Zealot) {
            return false;
        }
        assigned < if self == Self::Darwinist { 3 } else { 2 }
    }

    /// ExclusiveAgendas is symmetric. A duplicate passes this test but
    /// fails when actually added, skipping the four exclusion retries.
    pub fn compatible(self, leader: Option<Leader>, first: Option<Self>) -> bool {
        use Leader::*;
        use RandomAgenda::*;
        !matches!(
            (first, self),
            (Some(Sycophant), Sympathizer)
                | (Some(Sympathizer), Sycophant)
                | (Some(Paranoid), GreatWhiteFleet)
                | (Some(GreatWhiteFleet), Paranoid)
                | (Some(Exploitative), Environmentalist)
                | (Some(Environmentalist), Exploitative)
        ) && !matches!(
            (leader, self),
            (Some(Trajan), Expansionist)
                | (Some(QinShiHuang), WonderAdvocate)
                | (Some(Ramses), Exploitative | Environmentalist)
                | (Some(Pericles), CityStateAlly)
                | (Some(Cleopatra), StandingArmy | Paranoid)
                | (Some(Gilgamesh | Gandhi | JohnCurtin), Darwinist)
                | (Some(Frederick), CityStateAlly | CityStateProtector)
                | (Some(Harald), Paranoid | GreatWhiteFleet)
                | (Some(Pedro), GreatPersonAdvocate)
                | (Some(TeddyRoosevelt | BullMoose), Darwinist | Exploitative)
                | (Some(Hojo), Cultured | StandingArmy | Devout | Paranoid)
                | (Some(Peter), Cultured | Technophile)
                | (Some(Mvemba), Devout | Intolerant)
                | (Some(Seondeok), Technophile)
                | (Some(Shaka | GenghisKhan), Paranoid)
                | (Some(Catherine), Gossip)
                | (Some(Philip), Intolerant)
                | (Some(EleanorEngland | EleanorFrance), Populous)
                | (Some(Laurier), Exploitative)
                | (Some(Kupe), Environmentalist | Exploitative | Industrialist)
                | (Some(Suleiman), FunLoving)
                | (Some(MansaMusa), MoneyGrubber)
                | (Some(LadySixSky), Paranoid | Expansionist)
                | (Some(Ambiorix), StandingArmy)
                | (
                    Some(Alexander),
                    Turtler | Paranoid | CityStateProtector | Darwinist
                )
                | (Some(Cyrus), CityStateProtector)
                | (Some(Joao), Explorer)
                | (Some(Jadwiga), Devout)
        )
    }

    /// Static AgendaPreferredLeaders rows, independent of major AI strategies.
    pub fn preference(self, leader: Leader) -> usize {
        use Leader::*;
        use RandomAgenda::*;
        match (leader, self) {
            (Gandhi, NukeLover) => 70,
            (Gandhi, Populous) | (Kristina, GreatPersonAdvocate) => 20,
            (TeddyRoosevelt, Environmentalist) => 33,
            (Catherine, Gossip) => 15,
            (Gorgo | Philip | Peter, Sycophant)
            | (Lautaro | GenghisKhan | Jadwiga | Jayavarman, Sympathizer) => 10,
            _ => 0,
        }
    }
}
