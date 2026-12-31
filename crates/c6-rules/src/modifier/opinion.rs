//! Directed, independently timed standard major-civilization modifiers.
//! Values come from Leaders and the XP2 overrides.
use serde::{Deserialize, Serialize};

/// Which of the two signed lead requirements passed for the subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgendaLead {
    High,
    Low,
}

indexed_enum! {
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Opinion {
    Friendship, Alliance, Denounced, JointWar, SharedEmergency, Espionage,
    RazedCity, CultureBomb, Trade, SettledNearby, Archaeology, Grievances,
    ThirdPartyGrievances, LiberatedCity, OpenBorders, Delegation, Embassy,
    Occupation, Conversion, FriendlyMeeting, Demand, Peace,
    SameGovernment, DifferentGovernment, NearBorder, BrokenPledge, KeptPledge, NoPledge,
    SurpriseWarOnFriend, DenouncedFriend, FriendOfFriend, AlliedWithFriend,
    SurpriseWarOnEnemy, DenouncedEnemy, FriendOfEnemy, AlliedWithEnemy, AcceptedConversion,
    DefensivePact, LordOfMines, SixSkyNeighbor, SixSkyDistant,
    HighHappiness, LowHappiness, HighIndustry, LowIndustry, HighFaith, LowFaith,
    SycophantGolden, SycophantDark, SympathizerGolden, SympathizerDark, HighStandingArmy, LowStandingArmy,
    GreatPeopleLeading, GreatPeopleLagging, DistrictSpread, DistrictsLeading, DistrictsLagging, TurtlerPeaceful, TurtlerConquest, Exploitation, Environment, Maat,
    BlackQueen, LastVikingKing, Fleet,
    UninvolvedMinors, InvolvedMinors, NoEnvoyCompetition, EnvoyCompetition,
    SaintHigh, SaintLow, CheomseongdaeHigh, CheomseongdaeLow,
    HighScience, LowScience, HighCulture, LowCulture, MoneyGrubber, HighAirpower, LowAirpower,
    PedroLeading, PedroLagging, QinLeading, QinLagging, WondersLeading, WondersLagging,
    ProgressLeading, ProgressLagging,
    OptimusPrinceps, Expansionist, QueenOfNile, Bushido, AmbiorixArmy, Paranoid,
    MauryaNeighbor, MauryaDistant, TomyrisFriend, EnkiduFriend, TomyrisSurpriseWar, EnkiduDenouncedFriend,
    HighCoastal, LowCoastal, HighMountain, LowMountain, SharedHome, OverseasCities,
    HighWalls, LowWalls, ManyAlliances, FewAlliances,
    HornChestLoins, Lawgiver, PatronOfArts, HorseLord, KublaiPax, AngevinEmpire, Zealot, Billionaire, EndToSuffering,
    JoaoLeading, JoaoLagging, ExplorerLeading, ExplorerLagging, HighPopulation, LowPopulation, PromotedUnits,
    Ayyubid, ReligionReceived, ReligionMissing, CounterReformerSame, CounterReformerConverted, IntolerantSame, IntolerantConverted,
    ArchipelagicState, EthiopianHighlands, RavenBanner, CanadianExpeditionary,
    ShortLifeGlory, Opportunist, TrieuDefender, CurtinOccupation, CurtinLiberation,
    NeighborWar, NeighborPeace, ContinentAttacked, ContinentPeaceful, DesiredLuxury, NoDesiredLuxury, SpiritOfTucapel, WithYourShield, Peacekeeper, Warmonger, Kaitiakitanga, IdeologueSame, IdeologueDifferent,
}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpinionDef {
    pub kind: Opinion,
    /// Initial amount, per-incident amount or signed percentage.
    pub amount: i32,
    /// Owner activations per point after removal. Zero clears immediately.
    pub recovery: u8,
}

impl OpinionDef {
    pub fn for_grievances(self, balance: i32) -> i32 {
        let floor = match self.kind {
            Opinion::Grievances => -60,
            Opinion::ThirdPartyGrievances => -40,
            _ => unreachable!(),
        };
        (balance.max(0).saturating_mul(self.amount) / 100).max(floor)
    }

    /// Simple Accumulates passes the previous score along with the initial
    /// amount to an already additive operation. Espionage passes only its
    /// transgression amount.
    pub fn incident(self, current: i32) -> i32 {
        let extra = match self.kind {
            Opinion::Demand | Opinion::RazedCity | Opinion::CultureBomb => current,
            _ => 0,
        };
        current.saturating_add(extra).saturating_add(self.amount)
    }

    pub fn accumulate(self, value: &mut i32, turns: &mut u8) {
        let (interval, limit) = match self.kind {
            MauryaNeighbor => (10, -25),
            MauryaDistant => (5, 15),
            TomyrisFriend => (10, 12),
            NeighborWar => (3, -10),
            NeighborPeace => (10, 10),
            TrieuDefender if *value < 0 => (5, -12),
            TrieuDefender => (10, 8),
            _ => return,
        };
        if *value != limit {
            *turns += 1;
            if *turns >= interval {
                *turns = 0;
                *value += limit.signum();
            }
        }
    }

    pub fn recover(self, value: &mut i32, turns: &mut u8) {
        if *value != 0 {
            *turns += 1;
            if *turns >= self.recovery {
                *turns = 0;
                *value -= value.signum();
            }
        }
    }
}

impl crate::Leader {
    pub const fn strength_opinion(self) -> Option<Opinion> {
        match self {
            Self::Gitarja => Some(ArchipelagicState),
            Self::Matthias => Some(RavenBanner),
            Self::Laurier => Some(CanadianExpeditionary),
            Self::Catherine => Some(BlackQueen),
            Self::Harald => Some(LastVikingKing),
            Self::Trajan => Some(OptimusPrinceps),
            Self::Cleopatra => Some(QueenOfNile),
            Self::Hojo => Some(Bushido),
            Self::Shaka => Some(HornChestLoins),
            Self::Suleiman => Some(Lawgiver),
            Self::Kristina => Some(PatronOfArts),
            Self::KublaiChina | Self::KublaiMongolia => Some(KublaiPax),
            _ => None,
        }
    }

    pub const fn district_spread(self) -> Option<Opinion> {
        match self {
            Self::Hammurabi => Some(DistrictSpread),
            _ => None,
        }
    }

    pub const fn district_threshold(self) -> Option<[Opinion; 2]> {
        match self {
            Self::Amanitore => Some([DistrictsLeading, DistrictsLagging]),
            _ => None,
        }
    }

    /// Agendas that compare city locations on founding, occupation and destruction.
    pub const fn geography_opinions(self) -> Option<[Opinion; 2]> {
        match self {
            Self::RobertTheBruce => Some([NeighborWar, NeighborPeace]),
            Self::TeddyRoosevelt => Some([ContinentAttacked, ContinentPeaceful]),
            Self::Dido => Some([HighCoastal, LowCoastal]),
            Self::Pachacuti => Some([HighMountain, LowMountain]),
            Self::Victoria => Some([SharedHome, OverseasCities]),
            Self::LadySixSky => Some([SixSkyNeighbor, SixSkyDistant]),
            Self::Chandragupta => Some([MauryaNeighbor, MauryaDistant]),
            _ => None,
        }
    }
}

impl Opinion {
    /// Only the upper cutoff truncates and guarantees a place for rank one.
    pub fn rank_bracket(self, rank: usize, majors: usize) -> Option<AgendaLead> {
        let top = if self == HornChestLoins {
            70.0_f32
        } else {
            65.0
        };
        let count = majors as f32;
        if majors <= 1 {
            None
        } else if rank <= (((1.0 - top * 0.01) * count) as usize).max(1) {
            Some(AgendaLead::High)
        } else if rank as f32 >= (1.0_f32 - 30.0 * 0.01) * count {
            Some(AgendaLead::Low)
        } else {
            None
        }
    }

    pub const fn def(self) -> OpinionDef {
        DEFINITIONS[self as usize]
    }
}

use Opinion::*;
const fn row(kind: Opinion, amount: i32, recovery: u8) -> OpinionDef {
    OpinionDef {
        kind,
        amount,
        recovery,
    }
}

pub const DEFINITIONS: [OpinionDef; Opinion::COUNT] = [
    row(Friendship, 9, 10),
    row(Alliance, 18, 10),
    row(Denounced, -9, 10),
    row(JointWar, 5, 20),
    row(SharedEmergency, 4, 6),
    row(Espionage, -5, 15),
    row(RazedCity, -20, 20),
    row(CultureBomb, -10, 10),
    row(Trade, 2, 0),
    row(SettledNearby, -3, 10),
    row(Archaeology, -5, 0),
    row(Grievances, -20, 2),
    row(ThirdPartyGrievances, -10, 0),
    row(LiberatedCity, 20, 20),
    row(OpenBorders, 3, 0),
    row(Delegation, 3, 0),
    row(Embassy, 5, 0),
    row(Occupation, -18, 0),
    row(Conversion, -9, 10),
    row(FriendlyMeeting, 2, 10),
    row(Demand, -5, 5),
    // Simple effects activate only when initial != current. The nominal
    // +1/25 (maximum 5) never starts from the default zero.
    row(Peace, 0, 0),
    // Governments supply their own signed intolerance.
    row(SameGovernment, 0, 0),
    row(DifferentGovernment, 0, 0),
    row(NearBorder, -2, 10),
    row(BrokenPledge, -6, 15),
    row(KeptPledge, 4, 15),
    row(NoPledge, -3, 10),
    row(SurpriseWarOnFriend, -8, 0),
    row(DenouncedFriend, -6, 0),
    row(FriendOfFriend, 6, 0),
    row(AlliedWithFriend, 8, 0),
    row(SurpriseWarOnEnemy, 8, 0),
    row(DenouncedEnemy, 6, 0),
    row(FriendOfEnemy, -6, 0),
    row(AlliedWithEnemy, -8, 0),
    row(AcceptedConversion, 5, 0),
    row(DefensivePact, 9, 0),
    row(LordOfMines, 8, 0),
    row(SixSkyNeighbor, -8, 0),
    row(SixSkyDistant, 8, 0),
    row(HighHappiness, 6, 0),
    row(LowHappiness, -6, 0),
    row(HighIndustry, 6, 0),
    row(LowIndustry, -6, 0),
    row(HighFaith, 6, 0),
    row(LowFaith, -6, 0),
    row(SycophantGolden, 6, 0),
    row(SycophantDark, -6, 0),
    row(SympathizerGolden, -6, 0),
    row(SympathizerDark, 6, 0),
    row(HighStandingArmy, 6, 0),
    row(LowStandingArmy, -6, 0),
    row(GreatPeopleLeading, -6, 0),
    row(GreatPeopleLagging, 6, 0),
    row(DistrictSpread, 0, 0),
    row(DistrictsLeading, 8, 0),
    row(DistrictsLagging, -8, 0),
    row(TurtlerPeaceful, 4, 0),
    row(TurtlerConquest, -6, 0),
    row(Exploitation, 10, 0),
    row(Environment, 6, 0),
    row(Maat, 10, 0),
    row(BlackQueen, 8, 0),
    row(LastVikingKing, 8, 0),
    row(Fleet, 6, 0),
    row(UninvolvedMinors, 12, 0),
    row(InvolvedMinors, -5, 0),
    row(NoEnvoyCompetition, 12, 0),
    row(EnvoyCompetition, -6, 0),
    row(SaintHigh, 8, 0),
    row(SaintLow, -8, 0),
    row(CheomseongdaeHigh, 8, 0),
    row(CheomseongdaeLow, -8, 0),
    row(HighScience, 6, 0),
    row(LowScience, -6, 0),
    row(HighCulture, 6, 0),
    row(LowCulture, -6, 0),
    row(MoneyGrubber, 6, 0),
    row(HighAirpower, 6, 0),
    row(LowAirpower, -6, 0),
    row(PedroLeading, -12, 0),
    row(PedroLagging, 8, 0),
    row(QinLeading, -12, 0),
    row(QinLagging, 8, 0),
    row(WondersLeading, -6, 0),
    row(WondersLagging, 6, 0),
    row(ProgressLeading, 7, 0),
    row(ProgressLagging, -7, 0),
    row(OptimusPrinceps, 8, 0),
    row(Expansionist, 6, 0),
    row(QueenOfNile, 8, 0),
    row(Bushido, 8, 0),
    row(AmbiorixArmy, 4, 0),
    row(Paranoid, -6, 0),
    row(MauryaNeighbor, -5, 0),
    row(MauryaDistant, 5, 0),
    row(TomyrisFriend, 1, 0),
    row(EnkiduFriend, 12, 10),
    row(TomyrisSurpriseWar, -10, 10),
    row(EnkiduDenouncedFriend, -12, 10),
    row(HighCoastal, -8, 0),
    row(LowCoastal, 8, 0),
    row(HighMountain, -8, 0),
    row(LowMountain, 8, 0),
    row(SharedHome, 12, 0),
    row(OverseasCities, -5, 0),
    row(HighWalls, 8, 0),
    row(LowWalls, -8, 0),
    row(ManyAlliances, 8, 4),
    row(FewAlliances, -8, 0),
    row(HornChestLoins, 6, 0),
    row(Lawgiver, 8, 0),
    row(PatronOfArts, -8, 0),
    row(HorseLord, -6, 0),
    row(KublaiPax, 10, 0),
    row(AngevinEmpire, 8, 0),
    row(Zealot, 6, 0),
    row(Billionaire, 3, 0),
    row(EndToSuffering, 8, 0),
    row(JoaoLeading, 6, 0),
    row(JoaoLagging, -6, 0),
    row(ExplorerLeading, -6, 0),
    row(ExplorerLagging, 6, 0),
    row(HighPopulation, 6, 0),
    row(LowPopulation, -6, 0),
    row(PromotedUnits, 3, 0),
    row(Ayyubid, 8, 0),
    row(ReligionReceived, 12, 0),
    row(ReligionMissing, -7, 0),
    row(CounterReformerSame, 8, 0),
    row(CounterReformerConverted, -12, 0),
    row(IntolerantSame, 6, 0),
    row(IntolerantConverted, -8, 0),
    row(ArchipelagicState, 8, 2),
    row(EthiopianHighlands, 3, 0),
    row(RavenBanner, 8, 0),
    row(CanadianExpeditionary, 8, 0),
    row(ShortLifeGlory, 5, 0),
    row(Opportunist, 15, 0),
    row(TrieuDefender, 1, 0),
    row(CurtinOccupation, -2, 0),
    row(CurtinLiberation, 15, 10),
    row(NeighborWar, -2, 0),
    row(NeighborPeace, 2, 0),
    row(ContinentAttacked, -12, 0),
    row(ContinentPeaceful, 8, 0),
    row(DesiredLuxury, -6, 0),
    row(NoDesiredLuxury, 12, 0),
    row(SpiritOfTucapel, 3, 0),
    row(WithYourShield, 6, 2),
    row(Peacekeeper, 5, 0),
    row(Warmonger, -8, 0),
    row(Kaitiakitanga, 8, 0),
    row(IdeologueSame, 6, 0),
    row(IdeologueDifferent, -6, 0),
];

const _: () = {
    let mut i = 0;
    while i < DEFINITIONS.len() {
        assert!(DEFINITIONS[i].kind as usize == i);
        i += 1;
    }
};
