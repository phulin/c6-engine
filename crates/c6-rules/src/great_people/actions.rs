//! Great Person action requirements and permanent effects in Gathering Storm.
use crate::{DistrictRole as D, Era, ModifierDef, Predicate, Ruleset, StockIds};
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
    District(D),
    Near(Surrounding),
    SpaceProject,
    Artifacts,
    VisibleLuxury,
    Frontier,
    Wonder,
    NoCastle,
    Entertainment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Technology {
    Mathematics,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Eurekas(Era, Era, u8),
    Inspirations(Era, Era, u8),
    AllEurekas(Era),
    Eureka(Technology),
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
    pub effects: &'static [Effect],
}

impl super::Individual {
    pub fn action(&self) -> Option<Action> {
        use Effect::*;
        use Era::*;
        use Legacy::*;
        use Site::*;
        use Surrounding::*;
        let hub = District(D::CommercialHub);
        let center = District(D::Center);
        let industrial = District(D::IndustrialZone);
        let campus = District(D::Campus);
        let (site, effects): (Site, &'static [Effect]) = match self.key {
            "bi_sheng" => (center, &[ExtraDistrict, Eureka(Technology::Printing)]),
            "isidore_of_miletus" => (Wonder, &[Production(215)]),
            "james_of_st_george" => (
                NoCastle,
                &[
                    Grant(Building::AncientWalls),
                    Grant(Building::MedievalWalls),
                ],
            ),
            "filippo_brunelleschi" => (Wonder, &[Production(315)]),
            "leonardo_da_vinci" => (
                industrial,
                &[Retire(WorkshopCulture), Eurekas(Modern, Modern, 1)],
            ),
            "mimar_sinan" => (center, &[Retire(IndustrialBomb)]),
            "ada_lovelace" => (center, &[ExtraDistrict, Eureka(Technology::Computers)]),
            "gustave_eiffel" => (Wonder, &[Production(480)]),
            "james_watt" => (
                industrial,
                &[
                    Grant(Building::Workshop),
                    Grant(Building::Factory),
                    Retire(FactoryProduction),
                ],
            ),
            "alvar_aalto" => (center, &[Appeal(1)]),
            "nikola_tesla" => (industrial, &[RegionalProduction]),
            "robert_goddard" => (
                industrial,
                &[Retire(RocketEngineering), Eureka(Technology::Rocketry)],
            ),
            "john_a_roebling" => (center, &[HousingAmenities(2, 1)]),
            "jane_drew" => (center, &[HousingAmenities(4, 3)]),
            "sergei_korolev" => (SpaceProject, &[Production(1500)]),
            "charles_correa" => (center, &[Appeal(2)]),
            "joseph_paxton" => (Entertainment, &[RegionalEntertainment]),
            "wernher_von_braun" => (District(D::Spaceport), &[Retire(SpaceEngineering)]),
            "colaeus" => (VisibleLuxury, &[CopyResource, Faith(100)]),
            "marcus_licinius_crassus" => (Frontier, &[Annex, Gold(60)]),
            "zhang_qian" => (hub, &[IncomingGold, TradeCapacity]),
            "marco_polo" => (hub, &[IncomingGold, Trader, TradeCapacity]),
            "piero_de_bardi" => (hub, &[Gold(200), Envoys(1)]),
            "irene_of_athens" => (hub, &[GovernorTitle]),
            "giovanni_de_medici" => (
                hub,
                &[Grant(Building::Market), Grant(Building::Bank), BankSlots],
            ),
            "jakob_fugger" => (hub, &[Gold(200), Envoys(2)]),
            "raja_todar_mal" => (hub, &[Envoys(1), Retire(DomesticDistrictGold)]),
            "adam_smith" => (hub, &[GovernorTitle, Gold(500)]),
            "john_spilsbury" => (hub, &[GrantLuxury(Luxury::Toys, 1)]),
            "john_jacob_astor" => (hub, &[Gold(500), Envoys(2)]),
            "mary_katherine_goddard" => (hub, &[Retire(Journalism)]),
            "john_rockefeller" => (hub, &[Retire(StrategicTradeGold)]),
            "sarah_breedlove" => (hub, &[Retire(TradeTourism)]),
            "helena_rubinstein" => (hub, &[GrantLuxury(Luxury::Cosmetics, 2)]),
            "melitta_bentz" => (hub, &[Retire(AdditionalTradeTourism), TradeCapacity]),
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
            "hypatia" => (campus, &[Grant(Building::Library), Retire(Libraries)]),
            "abu_al_qasim_al_zahrawi" => (
                Any,
                &[Eurekas(Medieval, Renaissance, 1), Retire(LandHealing)],
            ),
            "hildegard_of_bingen" => (District(D::HolySite), &[AdjacencyScience, Faith(100)]),
            "omar_khayyam" => (
                campus,
                &[
                    Eurekas(Medieval, Renaissance, 2),
                    Inspirations(Medieval, Renaissance, 1),
                ],
            ),
            "galileo_galilei" => (Near(Mountain), &[SurroundingScience(250)]),
            "isaac_newton" => (
                campus,
                &[
                    Grant(Building::Library),
                    Grant(Building::University),
                    Retire(Universities),
                ],
            ),
            "emilie_du_chatelet" => (campus, &[Eurekas(Renaissance, Industrial, 3)]),
            "james_young" => (campus, &[RevealOil, Eurekas(Industrial, Modern, 2)]),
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
            "albert_einstein" => (campus, &[Retire(Laboratories), Eurekas(Modern, Atomic, 1)]),
            "alfred_nobel" => (
                campus,
                &[Eurekas(Modern, Atomic, 1), Retire(FreePersonPoints)],
            ),
            "janaki_ammal" => (Near(Rainforest), &[SurroundingScience(400)]),
            "mary_leakey" => (Artifacts, &[Retire(ArtifactTourism), ArtifactScience(350)]),
            "erwin_schrodinger" => (campus, &[Eurekas(Atomic, Information, 3)]),
            "abdus_salam" => (campus, &[AllEurekas(Information)]),
            "carl_sagan" => (SpaceProject, &[Production(3000)]),
            "stephanie_kwolek" => (District(D::Spaceport), &[Retire(SpaceProduction)]),
            _ => return None,
        };
        Some(Action { site, effects })
    }
    pub fn adjacent_healing(&self) -> i16 {
        match self.key {
            "abu_al_qasim_al_zahrawi" => 20,
            _ => 0,
        }
    }
}

pub(crate) fn install(r: &mut Ruleset, ids: StockIds) {
    use crate::{Channel::*, Domain, ModifierOp::*, TargetKind::*};
    use Legacy::*;
    use Predicate::*;
    let add = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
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
        for level in 1..=2 {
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
    r.global_modifiers.extend([
        add(
            City,
            SpaceProductionPercent,
            Retired(RocketEngineering),
            AddPercent(20),
        ),
        add(
            City,
            SpaceProductionPercent,
            Retired(SpaceEngineering),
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
            ResourceGrant(ids.oil, 3),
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
            AddPercent(300),
        ),
        add(
            Unit,
            Healing,
            All(vec![Retired(LandHealing), UnitDomain(Domain::Land)]),
            Add(5),
        ),
    ]);
    r.buildings[ids.workshop.index()].modifiers.push(add(
        City,
        YieldFlat,
        Retired(WorkshopCulture),
        AddYields(c6_core::Yields::whole(0, 0, 0, 0, 3, 0)),
    ));
    for (building, legacy, amount) in [
        (ids.library, Libraries, 1),
        (ids.university, Universities, 2),
        (ids.research_lab, Laboratories, 4),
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
