use super::*;

indexed_enum! {
/// A grant determines its trigger. The compiler can never register a kill
/// reward for a start-of-game event, even for a user-defined ruleset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ModifierHook {
    GameStart,
    CityFounded,
    CapitalAssigned,
    CityAcquired,
    CityConquered,
    RouteStarted,
    TraderMoved,
    TechCompleted,
    UnitDefeated,
    DedicationSelected,
    CampCleared,
    NewContinentFounded,
    DistrictCompleted,
    GoldenAgeStarted,
}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PostTrigger {
    CityAcquired,
    RouteStarted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnitTrigger {
    CapitalFounded,
    CapitalAssigned,
    Research(TechKind),
    Dedication(crate::Dedication),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CombatTrigger {
    Kill,
    Camp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RewardYield {
    Gold,
    Culture,
    Faith,
    Science,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grant {
    CheapestBuilding,
    FoundUnit(UnitKind),
    AcquiredUnit(UnitKind),
    StartTech(TechKind),
    StartBoost(TechKind),
    DedicationBoost(crate::Dedication, Era, TechKind),
    CapitalPopulation(u16),
    CapitalUnit(UnitTrigger, UnitKind),
    TradingPost(PostTrigger),
    CapitalRoad,
    AnnexTradePlot(u8),
    KillYield {
        yield_kind: RewardYield,
        percent: i32,
        earlier_era_only: bool,
    },
    Heal(CombatTrigger, i16),
    CampFaith(i32),
    CaptureEureka,
    CaptureInspiration,
    CaptureHeal(i16),
    ForeignContinentTradeCapacity(u8),
    ForeignContinentUnit(UnitClass),
    DistrictNavalUnit(c6_core::DistrictKind),
    GoldenAgeTradeCapacity(u8),
    FirstEraTechCulture {
        minimum: Era,
        science_multiplier: u8,
    },
}

impl Grant {
    pub const fn hook(self) -> ModifierHook {
        use Grant::*;
        match self {
            GoldenAgeTradeCapacity(_) => ModifierHook::GoldenAgeStarted,
            ForeignContinentTradeCapacity(_) | ForeignContinentUnit(_) => {
                ModifierHook::NewContinentFounded
            }
            DistrictNavalUnit(_) => ModifierHook::DistrictCompleted,
            CaptureEureka | CaptureInspiration | CaptureHeal(_) => ModifierHook::CityConquered,
            StartTech(_) | StartBoost(_) => ModifierHook::GameStart,
            DedicationBoost(..) | CapitalUnit(UnitTrigger::Dedication(_), _) => {
                ModifierHook::DedicationSelected
            }
            // OnCityBuilt also fires during transfer, but CopyBuildings then
            // replaces the new city's entire building list with the old one.
            CheapestBuilding
            | FoundUnit(_)
            | CapitalPopulation(_)
            | CapitalUnit(UnitTrigger::CapitalFounded, _) => ModifierHook::CityFounded,
            CapitalUnit(UnitTrigger::CapitalAssigned, _) => ModifierHook::CapitalAssigned,
            TradingPost(PostTrigger::CityAcquired) | CapitalRoad | AcquiredUnit(_) => {
                ModifierHook::CityAcquired
            }
            TradingPost(PostTrigger::RouteStarted) => ModifierHook::RouteStarted,
            AnnexTradePlot(_) => ModifierHook::TraderMoved,
            FirstEraTechCulture { .. } | CapitalUnit(UnitTrigger::Research(_), _) => {
                ModifierHook::TechCompleted
            }
            KillYield { .. } | Heal(CombatTrigger::Kill, _) => ModifierHook::UnitDefeated,
            CampFaith(_) | Heal(CombatTrigger::Camp, _) => ModifierHook::CampCleared,
        }
    }
}
