//! Great Person action requirements and permanent effects in Gathering Storm.
use crate::{DistrictRole as D, Era, ModifierDef, Predicate, Ruleset};
use c6_core::{BuildingKind, ResourceKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Legacy {
    Libraries,
    Universities,
    Laboratories,
    LandHealing,
    ArtifactTourism,
    SpaceProduction,
    FreePersonPoints,
    Journalism,
    DomesticDistrictGold,
    StrategicTradeGold,
    TradeTourism,
    AdditionalTradeTourism,
    IndustrialTourism,
    CampusTourism,
    WorkshopCulture,
    FactoryProduction,
    IndustrialBomb,
    RocketEngineering,
    SpaceEngineering,
    NavalRangedProduction,
    OceanNavigation,
    NavalCombat,
    DrakePlunder,
    ChingPlunder,
    NavalFlanking,
    LandFlanking,
    ReducedWeariness,
    GeneralWeariness,
    CityStateTradeFaith,
    RaiderProduction,
    MilitaryProduction,
    IroncladCoal,
    BattleshipCoal,
    SubmarineOil,
    TankOil,
    AdditionalRocketEngineering,
    AdditionalSpaceEngineering,
    AdditionalWorkshopCulture,
    AdditionalFactoryProduction,
}

impl Legacy {
    /// Bonuses applied to individual city components.
    pub const fn applies_to_city(self) -> bool {
        use Legacy::*;
        matches!(
            self,
            Libraries
                | Universities
                | Laboratories
                | WorkshopCulture
                | AdditionalWorkshopCulture
                | FactoryProduction
                | AdditionalFactoryProduction
                | MilitaryProduction
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surrounding {
    Mountain,
    NaturalWonder,
    Rainforest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Any,
    Owned,
    ForeignCampus,
    Enemy,
    Minor,
    PeacefulMinor,
    Suzerainty,
    District(D),
    Near(Surrounding),
    SpaceProject,
    Artifacts,
    VisibleLuxury,
    Frontier,
    Wonder,
    NoCastle,
    Entertainment,
    Experience,
    Military,
    NearbyTag(crate::AbilityTags),
    NearbyLand,
    NearbyEnemy,
    Single,
    Vacant,
    Barbarians,
    RelicSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Technology {
    Mathematics,
    Engineering,
    CelestialNavigation,
    Chemistry,
    Computers,
    Printing,
    Rocketry,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Building {
    Library,
    University,
    Market,
    Bank,
    AncientWalls,
    MedievalWalls,
    Workshop,
    Factory,
    Lighthouse,
    Shipyard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Eurekas(Era, Era, u8),
    Inspirations(Era, Era, u8),
    AllEurekas(Era),
    Eureka(Technology),
    BoostOrGrant(Technology),
    CampusWelfare,
    CultureScience(i32),
    WonderProduction(i32, i32),
    PurchaseProduction,
    AdjacencyTourism,
    FreeEnvoysHere(u8),
    TakeSuzerainty,
    AbsorbMinor(i16),
    ReinforceDistricts,
    NavalMeleeMovement(i32),
    Grant(Building),
    Retire(Legacy),
    Faith(i32),
    AdjacencyScience,
    SurroundingScience(i32),
    ArtifactScience(i32),
    Production(i32),
    RevealOil,
    Annex,
    CopyResource,
    Gold(i32),
    GovernorTitle,
    Envoys(u16),
    Trader,
    TradeCapacity,
    IncomingGold,
    BankSlots,
    GrantLuxury(Luxury, u8),
    ExtraDistrict,
    Appeal(i16),
    HousingAmenities(i16, i16),
    RegionalProduction,
    RegionalEntertainment,
    Promote,
    TrainingAbility(crate::training::Training),
    TrainNearby(crate::training::Training),
    ResetNearby,
    DamageEnemies,
    BestLandUnit,
    UnitGold,
    NearestTrader,
    HealLlaneros,
    Form(crate::MilitaryFormation),
    Spawn(Reinforcement, bool),
    Loyalty(i16),
    Relic,
    Convert,
    AirSlot,
    Technologies(u8),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Luxury {
    Toys,
    Cosmetics,
    Jeans,
    Perfume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub site: Site,
    /// XP2 processes attachment targets in enum order, then by ModifierId within each target.
    pub effects: &'static [Effect],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reinforcement {
    WarriorMonk,
    Bombard,
    Cavalry,
    SpecOps,
    Tank,
    ModernAt,
    Quadrireme,
    Privateer,
    Ironclad,
    Battleship,
    Submarine,
}
impl Reinforcement {
    pub(crate) fn stock(key: &str) -> Option<Self> {
        use Reinforcement::*;
        Some(match key {
            "warrior_monk" => WarriorMonk,
            "bombard" => Bombard,
            "cavalry" | "russian_cossack" | "hungary_huszar" => Cavalry,
            "spec_ops" => SpecOps,
            "tank" => Tank,
            "modern_at" => ModernAt,
            "quadrireme" => Quadrireme,
            "privateer" | "english_seadog" | "ottoman_barbary_corsair" => Privateer,
            "ironclad" => Ironclad,
            "battleship" | "brazilian_minas_geraes" => Battleship,
            "submarine" | "german_uboat" => Submarine,
            _ => return None,
        })
    }
}

impl super::Individual {
    pub fn action(&self) -> Option<Action> {
        use crate::MilitaryFormation::{Army, Corps};
        use Effect::*;
        use Era::*;
        use Legacy::*;
        use Reinforcement::*;
        use Site::*;
        use Surrounding::*;
        let harbor = District(D::Harbor);
        let hub = District(D::CommercialHub);
        let center = District(D::Center);
        let industrial = District(D::IndustrialZone);
        let campus = District(D::Campus);
        let (site, effects): (Site, &'static [Effect]) = match self.key {
            "commandante_jose_de_sucre" => (Vacant, &[BestLandUnit, HealLlaneros]),
            "commandante_paula_santander" => (Any, &[GovernorTitle, HealLlaneros]),
            "commandante_antonio_paez" => (
                NearbyTag(crate::AbilityTags::LIGHT_CAVALRY.or(crate::AbilityTags::HEAVY_CAVALRY)),
                &[TrainNearby(crate::training::Training::Paez), HealLlaneros],
            ),
            "commandante_urdaneta" => (NearbyLand, &[ResetNearby, HealLlaneros]),
            "commandante_marino" => (
                NearbyTag(crate::AbilityTags::MELEE.or(crate::AbilityTags::ANTI_CAVALRY)),
                &[TrainNearby(crate::training::Training::Marino), HealLlaneros],
            ),
            "commandante_macgregor" => (Experience, &[Promote, UnitGold, HealLlaneros]),
            "commandante_piar" => (
                Military,
                &[
                    TrainingAbility(crate::training::Training::Piar),
                    HealLlaneros,
                ],
            ),
            "commandante_narino" => (Any, &[TradeCapacity, NearestTrader, HealLlaneros]),
            "commandante_montilla" => (
                NearbyLand,
                &[
                    TrainNearby(crate::training::Training::Montilla),
                    HealLlaneros,
                ],
            ),
            "commandante_ribas" => (NearbyEnemy, &[DamageEnemies, HealLlaneros]),
            "boudica" => (Barbarians, &[Convert]),
            "hannibal_barca" | "artemisia" => (Experience, &[Promote]),
            "aethelflaed" => (center, &[Loyalty(2)]),
            "el_cid" | "gaius_duilius" => (Single, &[Form(Corps)]),
            "trung_trac" => (District(D::Encampment), &[Retire(GeneralWeariness)]),
            "dandara" => (Vacant, &[Spawn(WarriorMonk, true)]),
            "tupac_amaru" => (Enemy, &[ReinforceDistricts]),
            "hanno_the_navigator" => (Vacant, &[NavalMeleeMovement(2)]),
            "himerios" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::Himerios),
                ],
            ),
            "matthew_perry" => (Minor, &[TakeSuzerainty]),
            "imhotep" => (Wonder, &[WonderProduction(350, 175)]),
            "shah_jahan" => (Wonder, &[PurchaseProduction]),
            "kenzo_tange" => (Owned, &[AdjacencyTourism]),
            "zhou_daguan" => (PeacefulMinor, &[FreeEnvoysHere(3)]),
            "ibn_fadlan" => (hub, &[Retire(CityStateTradeFaith), TradeCapacity]),
            "stamford_raffles" => (Suzerainty, &[AbsorbMinor(10)]),
            "zhang_heng" => (
                campus,
                &[
                    BoostOrGrant(Technology::CelestialNavigation),
                    BoostOrGrant(Technology::Engineering),
                    BoostOrGrant(Technology::Mathematics),
                ],
            ),
            "ibn_khaldun" => (campus, &[HousingAmenities(2, 1), CampusWelfare]),
            "margaret_mead" => (ForeignCampus, &[CultureScience(1000)]),
            "timur" => (
                Experience,
                &[Promote, TrainingAbility(crate::training::Training::Timur)],
            ),
            "gustavus_adolphus" => (Vacant, &[Spawn(Bombard, true)]),
            "joan_of_arc" => (RelicSlot, &[Relic]),
            "ana_nzinga" => (Any, &[Envoys(1)]),
            "napoleon_bonaparte" | "santa_cruz" => (Single, &[Form(Army)]),
            "rani_lakshmibai" => (Vacant, &[Spawn(Cavalry, true)]),
            "simon_bolivar" => (center, &[Loyalty(4)]),
            "john_monash" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::JohnMonash),
                ],
            ),
            "marina_raskova" => (District(D::Aerodrome), &[AirSlot]),
            "samori_ture" => (Vacant, &[Spawn(SpecOps, true)]),
            "dwight_eisenhower" => (Any, &[Retire(MilitaryProduction)]),
            "georgy_zhukov" => (Any, &[Retire(LandFlanking)]),
            "douglas_macarthur" => (Vacant, &[Spawn(Tank, true), Retire(TankOil)]),
            "ahmad_shah_massoud" => (Vacant, &[Spawn(ModernAt, true)]),
            "vijaya_wimalaratne" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::VijayaWimalaratne),
                ],
            ),
            "sergey_gorshkov" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::SergeyGorshkov),
                ],
            ),
            "sudirman" => (center, &[Loyalty(6)]),
            "themistocles" => (
                Vacant,
                &[Spawn(Quadrireme, false), Retire(NavalRangedProduction)],
            ),
            "leif_erikson" => (Any, &[Retire(OceanNavigation)]),
            "rajendra_chola" => (Any, &[Retire(NavalCombat)]),
            // XP2 attaches district effects in ModifierId order. ACTIVE
            // expands capacity before FREE_TRADER_UNIT initializes the
            // Trader. Both GOLD modifiers follow the unit grant.
            "zheng_he" => (harbor, &[TradeCapacity, Trader, IncomingGold]),
            "francis_drake" => (Vacant, &[Retire(DrakePlunder), Spawn(Privateer, true)]),
            "yi_sun_sin" => (Vacant, &[Retire(IroncladCoal), Spawn(Ironclad, true)]),
            "ching_shih" => (Any, &[Gold(500), Retire(ChingPlunder)]),
            "horatio_nelson" => (
                harbor,
                &[
                    Retire(NavalFlanking),
                    Grant(Building::Lighthouse),
                    Grant(Building::Shipyard),
                ],
            ),
            "laskarina_bouboulina" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::LaskarinaBouboulina),
                ],
            ),
            "franz_von_hipper" => (Vacant, &[Spawn(Battleship, true), Retire(BattleshipCoal)]),
            "joaquim_marques_lisboa" => (Any, &[Retire(ReducedWeariness)]),
            "chester_nimitz" => (
                Vacant,
                &[
                    Retire(RaiderProduction),
                    Spawn(Submarine, true),
                    Retire(SubmarineOil),
                ],
            ),
            "grace_hopper" => (Any, &[Technologies(2)]),
            "clancy_fernando" => (
                Experience,
                &[
                    Promote,
                    TrainingAbility(crate::training::Training::ClancyFernando),
                ],
            ),
            "ferdinand_magellan" => (VisibleLuxury, &[Gold(300), CopyResource]),
            "togo_heihachiro" => (harbor, &[Loyalty(6)]),
            "bi_sheng" => (center, &[ExtraDistrict, Eureka(Technology::Printing)]),
            "isidore_of_miletus" => (Wonder, &[Production(215)]),
            // GameEventHandler attaches each target's modifiers in ModifierId
            // order. CASTLE precedes WALLS even in a city with neither.
            "james_of_st_george" => (
                NoCastle,
                &[
                    Grant(Building::MedievalWalls),
                    Grant(Building::AncientWalls),
                ],
            ),
            "filippo_brunelleschi" => (Wonder, &[Production(315)]),
            "leonardo_da_vinci" => (
                industrial,
                &[Eurekas(Modern, Modern, 1), Retire(WorkshopCulture)],
            ),
            "mimar_sinan" => (center, &[Retire(IndustrialBomb)]),
            "ada_lovelace" => (center, &[Eureka(Technology::Computers), ExtraDistrict]),
            "gustave_eiffel" => (Wonder, &[Production(480)]),
            "james_watt" => (
                industrial,
                &[
                    Retire(FactoryProduction),
                    Grant(Building::Factory),
                    Grant(Building::Workshop),
                ],
            ),
            "alvar_aalto" => (center, &[Appeal(1)]),
            "nikola_tesla" => (industrial, &[RegionalProduction]),
            "robert_goddard" => (
                industrial,
                &[Eureka(Technology::Rocketry), Retire(RocketEngineering)],
            ),
            "john_a_roebling" => (center, &[HousingAmenities(2, 1)]),
            "jane_drew" => (center, &[HousingAmenities(4, 3)]),
            "sergei_korolev" => (SpaceProject, &[Production(1500)]),
            "charles_correa" => (center, &[Appeal(2)]),
            "joseph_paxton" => (Entertainment, &[RegionalEntertainment]),
            "wernher_von_braun" => (District(D::Spaceport), &[Retire(SpaceEngineering)]),
            "colaeus" => (VisibleLuxury, &[Faith(100), CopyResource]),
            "marcus_licinius_crassus" => (Frontier, &[Gold(60), Annex]),
            // EXTRA_TRADE_ROUTE_CAPACITY also precedes FREE and GOLD.
            "zhang_qian" => (hub, &[TradeCapacity, IncomingGold]),
            "marco_polo" => (hub, &[TradeCapacity, Trader, IncomingGold]),
            "piero_de_bardi" => (hub, &[Gold(200), Envoys(1)]),
            "irene_of_athens" => (hub, &[GovernorTitle]),
            "giovanni_de_medici" => (
                hub,
                &[Grant(Building::Bank), BankSlots, Grant(Building::Market)],
            ),
            "jakob_fugger" => (hub, &[Gold(200), Envoys(2)]),
            "raja_todar_mal" => (hub, &[Retire(DomesticDistrictGold), Envoys(1)]),
            "adam_smith" => (hub, &[Gold(500), GovernorTitle]),
            "john_spilsbury" => (hub, &[GrantLuxury(Luxury::Toys, 1)]),
            "john_jacob_astor" => (hub, &[Gold(500), Envoys(2)]),
            "mary_katherine_goddard" => (hub, &[Retire(Journalism)]),
            "john_rockefeller" => (hub, &[Retire(StrategicTradeGold)]),
            "sarah_breedlove" => (hub, &[Retire(TradeTourism)]),
            "helena_rubinstein" => (hub, &[GrantLuxury(Luxury::Cosmetics, 2)]),
            "melitta_bentz" => (hub, &[TradeCapacity, Retire(AdditionalTradeTourism)]),
            "levi_strauss" => (hub, &[GrantLuxury(Luxury::Jeans, 2)]),
            "estee_lauder" => (hub, &[GrantLuxury(Luxury::Perfume, 2)]),
            "masaru_ibuka" => (District(D::IndustrialZone), &[Retire(IndustrialTourism)]),
            "jamsetji_tata" => (campus, &[Retire(CampusTourism)]),
            "aryabhata" => (campus, &[Eurekas(Classical, Medieval, 3)]),
            "euclid" => (
                campus,
                &[
                    Eurekas(Medieval, Medieval, 1),
                    Eureka(Technology::Mathematics),
                ],
            ),
            "hypatia" => (campus, &[Retire(Libraries), Grant(Building::Library)]),
            "abu_al_qasim_al_zahrawi" => (
                Any,
                &[Eurekas(Medieval, Renaissance, 1), Retire(LandHealing)],
            ),
            "hildegard_of_bingen" => (District(D::HolySite), &[Faith(100), AdjacencyScience]),
            "omar_khayyam" => (
                campus,
                &[
                    Inspirations(Medieval, Renaissance, 1),
                    Eurekas(Medieval, Renaissance, 2),
                ],
            ),
            "galileo_galilei" => (Near(Mountain), &[SurroundingScience(250)]),
            "isaac_newton" => (
                campus,
                &[
                    Grant(Building::Library),
                    Retire(Universities),
                    Grant(Building::University),
                ],
            ),
            "emilie_du_chatelet" => (campus, &[Eurekas(Renaissance, Industrial, 3)]),
            "james_young" => (campus, &[Eurekas(Industrial, Modern, 2), RevealOil]),
            "charles_darwin" => (Near(NaturalWonder), &[SurroundingScience(500)]),
            "dmitri_mendeleev" => (
                campus,
                &[
                    Eurekas(Industrial, Industrial, 1),
                    Eureka(Technology::Chemistry),
                ],
            ),
            "alan_turing" => (
                campus,
                &[Eurekas(Modern, Modern, 1), Eureka(Technology::Computers)],
            ),
            "albert_einstein" => (campus, &[Eurekas(Modern, Atomic, 1), Retire(Laboratories)]),
            "alfred_nobel" => (
                campus,
                &[Eurekas(Modern, Atomic, 1), Retire(FreePersonPoints)],
            ),
            "janaki_ammal" => (Near(Rainforest), &[SurroundingScience(400)]),
            "mary_leakey" => (Artifacts, &[ArtifactScience(350), Retire(ArtifactTourism)]),
            "erwin_schrodinger" => (campus, &[Eurekas(Atomic, Information, 3)]),
            "abdus_salam" => (campus, &[AllEurekas(Information)]),
            "carl_sagan" => (SpaceProject, &[Production(3000)]),
            "stephanie_kwolek" => (District(D::Spaceport), &[Retire(SpaceProduction)]),
            _ => return None,
        };
        Some(Action { site, effects })
    }
    pub fn enters_foreign_lands(&self) -> bool {
        matches!(self.key, "zhou_daguan" | "matthew_perry")
    }
    pub fn adjacent_healing(&self) -> i16 {
        match self.key {
            "abu_al_qasim_al_zahrawi" => 20,
            _ => 0,
        }
    }
}

pub(crate) fn install(r: &mut Ruleset) {
    use crate::{Channel::*, Domain, ModifierOp::*, TargetKind::*};
    use Legacy::*;
    use Predicate::*;
    let add = ModifierDef::new;
    let gold = |amount| c6_core::Yields {
        gold: amount,
        ..c6_core::Yields::ZERO
    };
    for d in &mut r.districts {
        let legacy = match d.role {
            D::Campus => CampusTourism,
            D::IndustrialZone => IndustrialTourism,
            _ => continue,
        };
        d.modifiers
            .push(add(City, TourismFlat, Retired(legacy), Add(10)));
    }
    for channel in [TradeReceived, TradeToOrigin] {
        for level in 1..=3 {
            r.global_modifiers.push(add(
                City,
                channel,
                All(vec![InternationalRoute, IncomingTradeBonus(level)]),
                AddYields(gold(200)),
            ));
        }
    }
    r.global_modifiers.push(ModifierDef::flag(
        crate::RuleFlag::DistrictCultureBombOwned,
        All(vec![
            Retired(IndustrialBomb),
            DistrictRole(D::IndustrialZone),
        ]),
    ));
    use crate::UnitClass as U;
    let naval = |legacy| {
        All(vec![
            Retired(legacy),
            AbilityTags(crate::AbilityTags::ADMIRAL),
        ])
    };
    r.global_modifiers.extend([
        add(
            City,
            UnitProductionPercent,
            All(vec![Retired(MilitaryProduction), MilitaryUnit]),
            AddPercent(5),
        ),
        add(
            City,
            UnitProductionPercent,
            All(vec![
                Retired(NavalRangedProduction),
                PromotionClass(U::NavalRanged),
            ]),
            AddPercent(20),
        ),
        add(
            City,
            UnitProductionPercent,
            All(vec![
                Retired(RaiderProduction),
                PromotionClass(U::NavalRaider),
            ]),
            AddPercent(20),
        ),
        add(Unit, SightRange, naval(OceanNavigation), Add(1)),
        add(Combat, CombatStrength, naval(NavalCombat), Add(3)),
        add(
            Unit,
            PlunderYieldPercent,
            naval(DrakePlunder),
            AddPercent(50),
        ),
        add(
            Unit,
            PlunderYieldPercent,
            naval(ChingPlunder),
            AddPercent(60),
        ),
        add(Unit, FlankingPercent, naval(NavalFlanking), AddPercent(50)),
        add(
            Unit,
            FlankingPercent,
            All(vec![
                Retired(LandFlanking),
                AbilityTags(crate::AbilityTags::LAND_TRAINING),
            ]),
            AddPercent(50),
        ),
        add(
            Player,
            WearinessPercent,
            Retired(GeneralWeariness),
            AddPercent(-25),
        ),
        add(
            City,
            TradeSent,
            All(vec![Retired(CityStateTradeFaith), CityStateRoute]),
            AddYields(c6_core::Yields {
                faith: 200,
                ..c6_core::Yields::ZERO
            }),
        ),
        add(
            Player,
            WearinessPercent,
            Retired(ReducedWeariness),
            AddPercent(-25),
        ),
        add(
            Player,
            FreeResource,
            Retired(IroncladCoal),
            ResourceGrant(ResourceKind::Coal, 1),
        ),
        add(
            Player,
            FreeResource,
            Retired(BattleshipCoal),
            ResourceGrant(ResourceKind::Coal, 1),
        ),
        add(
            Player,
            FreeResource,
            Retired(SubmarineOil),
            ResourceGrant(ResourceKind::Oil, 1),
        ),
        add(
            Player,
            FreeResource,
            Retired(TankOil),
            ResourceGrant(ResourceKind::Oil, 1),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(RocketEngineering),
            AddPercent(20),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(AdditionalRocketEngineering),
            AddPercent(20),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(SpaceEngineering),
            AddPercent(100),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(AdditionalSpaceEngineering),
            AddPercent(100),
        ),
        add(Player, DiplomaticVisibility, Retired(Journalism), Add(1)),
        add(
            Player,
            TradeTourismPercent,
            Retired(TradeTourism),
            AddPercent(25),
        ),
        add(
            Player,
            TradeTourismPercent,
            Retired(AdditionalTradeTourism),
            AddPercent(25),
        ),
        add(
            City,
            TradeSent,
            All(vec![
                Retired(DomesticDistrictGold),
                Not(Box::new(InternationalRoute)),
            ]),
            PerSpecialtyDistrict(gold(50)),
        ),
        add(
            City,
            TradeSent,
            Retired(StrategicTradeGold),
            PerDestinationResource(crate::ResourceClass::Strategic, gold(200)),
        ),
        add(
            Player,
            FreeResource,
            Retired(StrategicTradeGold),
            ResourceGrant(ResourceKind::Oil, 3),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(SpaceProduction),
            AddPercent(100),
        ),
        add(
            City,
            WorkTourismPercent,
            All(vec![
                Retired(ArtifactTourism),
                Work(crate::WorkKind::Artifact),
            ]),
            AddPercent(200),
        ),
        add(
            Unit,
            Healing,
            All(vec![Retired(LandHealing), UnitDomain(Domain::Land)]),
            Add(5),
        ),
    ]);
    for legacy in [WorkshopCulture, AdditionalWorkshopCulture] {
        r.buildings[BuildingKind::Workshop.index()]
            .modifiers
            .push(add(
                City,
                YieldFlat,
                Retired(legacy),
                AddYields(c6_core::Yields::whole(0, 0, 0, 0, 3, 0)),
            ));
    }
    for (building, legacy, amount) in [
        (BuildingKind::Library, Libraries, 1),
        (BuildingKind::University, Universities, 2),
        (BuildingKind::ResearchLab, Laboratories, 4),
    ] {
        for b in r
            .buildings
            .iter_mut()
            .filter(|b| b.kind == building || b.replaces == Some(building))
        {
            b.modifiers.push(add(
                City,
                YieldFlat,
                Retired(legacy),
                AddYields(c6_core::Yields {
                    science: amount * 100,
                    ..c6_core::Yields::ZERO
                }),
            ));
        }
    }
}
