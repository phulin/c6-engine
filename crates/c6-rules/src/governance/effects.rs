use super::*;

pub(super) fn effects(key: &str) -> Vec<ModifierDef> {
    use crate::UnitClass as Class;
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    use TargetKind::*;
    let effect = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
    let production =
        |condition, pct| effect(City, UnitProductionPercent, condition, AddPercent(pct));
    let infantry = |era| {
        All(vec![
            UnitEraAtMost(era),
            Any(vec![
                UnitClass(Class::Melee),
                UnitClass(Class::AntiCavalry),
                UnitClass(Class::Ranged),
            ]),
        ])
    };
    let cavalry = |era| {
        All(vec![
            UnitEraAtMost(era),
            Any(vec![
                UnitClass(Class::LightCavalry),
                UnitClass(Class::HeavyCavalry),
            ]),
        ])
    };
    let fleet = |era| All(vec![UnitEraAtMost(era), UnitDomain(Domain::Sea)]);
    let strength = |condition, bonus| effect(Combat, CombatStrength, condition, Add(bonus));
    let flat = |condition, yields| effect(City, YieldFlat, condition, AddYields(yields));
    let wonder = |era| {
        effect(
            City,
            WonderProductionPercent,
            WonderEraAtMost(era),
            AddPercent(15),
        )
    };
    match key {
        "synthetic_technocracy" => vec![
            effect(City, ProjectProductionPercent, Always, AddPercent(30)),
            effect(City, CityPower, Always, Add(3)),
            effect(Player, TourismPercent, Always, AddPercent(-10)),
        ],
        "cryptography" => vec![
            effect(Player, SpyOffense, Always, Add(1)),
            effect(Player, SpyDefense, Always, Add(2)),
        ],
        "machiavellianism" => vec![
            production(UnitClass(Class::Spy), 50),
            effect(Player, SpyTimePercent, Always, AddPercent(-25)),
        ],
        "theocracy" => vec![
            effect(Unit, TheologicalStrength, ReligiousUnit, Add(5)),
            effect(
                City,
                YieldFlat,
                HasGovernor,
                PerPopulation(Yields {
                    faith: 50,
                    ..Yields::ZERO
                }),
            ),
        ],
        "communism" => vec![effect(
            City,
            YieldFlat,
            HasGovernor,
            PerPopulation(Yields {
                production: 60,
                ..Yields::ZERO
            }),
        )],
        "autocracy" => vec![
            flat(IsCapital, Yields::whole(1, 1, 1, 1, 1, 1)),
            effect(City, WonderProductionPercent, Always, AddPercent(10)),
        ],
        "oligarchy" => vec![strength(
            Any(vec![
                UnitClass(Class::Melee),
                UnitClass(Class::AntiCavalry),
                UnitClass(Class::NavalMelee),
            ]),
            4,
        )],
        "classical_republic" => vec![
            effect(City, Amenities, SpecialtyDistricts(1), Add(1)),
            effect(City, Housing, SpecialtyDistricts(1), Add(1)),
        ],
        "monarchy" => vec![effect(
            City,
            BuildingProductionPercent,
            ProducingWalls,
            AddPercent(50),
        )],
        "merchant_republic" => vec![effect(
            City,
            DistrictProductionPercent,
            Always,
            AddPercent(15),
        )],
        "fascism" => vec![strength(Always, 5), production(Always, 50)],
        "discipline" => vec![strength(CombatVsBarbarian, 5)],
        "urban_planning" => vec![flat(Always, Yields::whole(0, 1, 0, 0, 0, 0))],
        "god_king" => vec![flat(IsCapital, Yields::whole(0, 0, 1, 0, 0, 1))],
        "agoge" => vec![production(infantry(Era::Classical), 50)],
        "feudal_contract" => vec![production(infantry(Era::Renaissance), 50)],
        "grande_armee" => vec![production(infantry(Era::Modern), 50)],
        "military_first" => vec![production(infantry(Era::Future), 50)],
        "maritime_industries" => vec![production(fleet(Era::Classical), 100)],
        "press_gangs" => vec![production(fleet(Era::Industrial), 100)],
        "international_waters" => vec![production(fleet(Era::Future), 100)],
        "maneuver" => vec![production(cavalry(Era::Classical), 50)],
        "chivalry" => vec![production(cavalry(Era::Industrial), 50)],
        "lightning_warfare" => vec![production(cavalry(Era::Future), 50)],
        "strategic_air_force" => vec![production(UnitDomain(Domain::Air), 50)],
        "raid" => vec![effect(Player, PillageYieldPercent, Always, AddPercent(50))],
        "total_war" => vec![
            effect(Player, PillageYieldPercent, Always, AddPercent(50)),
            effect(Unit, PlunderYieldPercent, Always, AddPercent(50)),
        ],
        "conscription" => vec![effect(Player, MaintenanceDiscount, Always, Add(1))],
        "levee_en_masse" => vec![effect(Player, MaintenanceDiscount, Always, Add(2))],
        "colonization" => vec![production(Settler, 50)],
        "ilkum" => vec![production(Builder, 30)],
        "serfdom" => vec![effect(Player, TrainedBuilderCharges, Always, Add(2))],
        "public_works" => vec![
            production(Builder, 30),
            effect(Player, TrainedBuilderCharges, Always, Add(2)),
        ],
        "charismatic_leader" => vec![effect(Player, InfluencePerTurn, Always, Add(2))],
        "gunboat_diplomacy" => vec![
            effect(Player, InfluencePerTurn, Always, Add(4)),
            ModifierDef::flag(crate::RuleFlag::CityStateOpenBorders, Always),
        ],
        "corvee" => vec![wonder(Era::Classical)],
        "gothic_architecture" => vec![wonder(Era::Renaissance)],
        "skyscrapers" => vec![wonder(Era::Future)],
        "limes" => vec![effect(
            City,
            BuildingProductionPercent,
            ProducingWalls,
            AddPercent(100),
        )],
        "insulae" => vec![effect(City, Housing, SpecialtyDistricts(2), Add(1))],
        "medina_quarter" => vec![effect(City, Housing, SpecialtyDistricts(3), Add(2))],
        "liberalism" => vec![effect(City, Amenities, SpecialtyDistricts(2), Add(1))],
        "new_deal" => vec![
            effect(City, Amenities, SpecialtyDistricts(3), Add(2)),
            effect(City, Housing, SpecialtyDistricts(3), Add(4)),
        ],
        "natural_philosophy"
        | "scripture"
        | "town_charters"
        | "naval_infrastructure"
        | "craftsmen"
        | "aesthetics"
        | "five_year_plan"
        | "economic_union"
        | "sports_media" => {
            use crate::DistrictRole as Role;
            let roles: &[Role] = match key {
                "natural_philosophy" => &[Role::Campus],
                "scripture" => &[Role::HolySite],
                "town_charters" => &[Role::CommercialHub],
                "naval_infrastructure" => &[Role::Harbor],
                "craftsmen" => &[Role::IndustrialZone],
                "five_year_plan" => &[Role::Campus, Role::IndustrialZone],
                "economic_union" => &[Role::CommercialHub, Role::Harbor],
                _ => &[Role::TheaterSquare],
            };
            roles
                .iter()
                .map(|&role| {
                    effect(
                        City,
                        DistrictAdjacencyPercent,
                        DistrictRole(role),
                        AddPercent(100),
                    )
                })
                .collect()
        }
        "praetorium" => vec![effect(City, LoyaltyPerTurn, HasGovernor, Add(2))],
        "limitanei" => vec![effect(City, GarrisonLoyalty, Always, Add(2))],
        "martial_law" => vec![effect(City, GarrisonLoyalty, Always, Add(4))],
        "colonial_offices" => vec![effect(
            City,
            LoyaltyPerTurn,
            Not(Box::new(HomeContinent)),
            Add(3),
        )],
        "automated_workforce" => vec![effect(City, LoyaltyPerTurn, Always, Add(-5))],
        "logistics" => vec![effect(Unit, MovementAllowance, FriendlyTerritory, Add(1))],
        _ => trade::effects(key),
    }
}
