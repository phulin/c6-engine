use super::*;

pub(super) fn training(class: UnitClass, first: Era, last: Era, percent: i32) -> ModifierDef {
    ModifierDef {
        target: TargetKind::City,
        channel: Channel::UnitProductionPercent,
        predicate: Predicate::TrainingClass { class, first, last },
        op: ModifierOp::AddPercent(percent),
    }
}

pub(super) fn effects(key: &str) -> Vec<ModifierDef> {
    use crate::UnitClass as Class;
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    use TargetKind::*;
    let effect = ModifierDef::new;
    let production =
        |condition, pct| effect(City, UnitProductionPercent, condition, AddPercent(pct));
    let infantry = |last| {
        // Only Agoge has a Classical Ranged row. Its successors resume
        // at Medieval and retain the Ancient row.
        let mut rows = vec![
            training(Class::Melee, Era::Ancient, last, 50),
            training(Class::AntiCavalry, Era::Ancient, last, 50),
        ];
        if last == Era::Classical {
            rows.push(training(Class::Ranged, Era::Ancient, last, 50));
        } else {
            rows.push(training(Class::Ranged, Era::Ancient, Era::Ancient, 50));
            rows.push(training(Class::Ranged, Era::Medieval, last, 50));
        }
        rows
    };
    let cavalry = |last| {
        vec![
            training(Class::LightCavalry, Era::Ancient, last, 50),
            training(Class::HeavyCavalry, Era::Ancient, last, 50),
        ]
    };
    let fleet = |last| {
        vec![
            training(Class::NavalMelee, Era::Ancient, last, 100),
            training(Class::NavalRaider, Era::Ancient, last, 100),
            training(Class::NavalRanged, Era::Ancient, last, 100),
        ]
    };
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
        "cryptography" => vec![
            effect(Player, SpyOffense, Always, Add(1)),
            effect(Player, SpyDefense, Always, Add(2)),
        ],
        "discipline" => vec![strength(CombatVsBarbarian, 5)],
        "urban_planning" => vec![flat(Always, Yields::whole(0, 1, 0, 0, 0, 0))],
        "god_king" => vec![flat(IsCapital, Yields::whole(0, 0, 1, 0, 0, 1))],
        "agoge" => infantry(Era::Classical),
        "feudal_contract" => infantry(Era::Renaissance),
        "grande_armee" => infantry(Era::Modern),
        "military_first" => infantry(Era::Information),
        "maritime_industries" => fleet(Era::Classical),
        "press_gangs" => fleet(Era::Industrial),
        "international_waters" => fleet(Era::Information),
        "maneuver" => cavalry(Era::Classical),
        "chivalry" => cavalry(Era::Industrial),
        "lightning_warfare" => cavalry(Era::Information),
        "strategic_air_force" => vec![
            training(Class::AirFighter, Era::Information, Era::Information, 50),
            training(Class::AirBomber, Era::Information, Era::Information, 50),
            training(Class::NavalCarrier, Era::Atomic, Era::Information, 50),
        ],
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
        "limes" => {
            use c6_core::BuildingKind::*;
            [AncientWalls, MedievalWalls, RenaissanceWalls, Tsikhe]
                .into_iter()
                .map(|b| {
                    effect(
                        City,
                        BuildingProductionPercent,
                        ProducingBuilding(b),
                        AddPercent(100),
                    )
                })
                .collect()
        }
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
        // XP2 updates the garrison amount and retains the Base Overall row.
        "martial_law" => vec![
            effect(City, GarrisonLoyalty, Always, Add(4)),
            effect(Player, WearinessPercent, Always, AddPercent(-25)),
        ],
        "colonial_offices" => vec![
            effect(City, GrowthPercent, ForeignContinentCity, AddPercent(15)),
            effect(City, LoyaltyPerTurn, ForeignContinentCity, Add(3)),
        ],
        "automated_workforce" => vec![
            effect(City, ProjectProductionPercent, Always, AddPercent(20)),
            effect(City, Amenities, Always, Add(-1)),
            effect(City, LoyaltyPerTurn, Always, Add(-5)),
        ],
        "logistics" => vec![effect(Unit, MovementAllowance, FriendlyTerritory, Add(1))],
        _ => trade::effects(key),
    }
}
