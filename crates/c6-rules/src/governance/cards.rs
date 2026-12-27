//! Effects that depend on stock IDs or combine multiple rule hooks.
use crate::{
    Channel::*, DistrictRole as D, GreatPersonClass as G, ModifierDef, ModifierOp::*, Predicate::*,
    Ruleset, TargetKind::*, UnitClass as U,
};
use c6_core::Yields as Y;

pub(super) fn attach(r: &mut Ruleset) {
    let building = |key: &str| {
        HasBuilding(
            r.buildings
                .iter()
                .find(|b| b.key == key)
                .expect("policy building")
                .kind,
        )
    };
    let district = |key: &str| {
        HasDistrict(
            r.districts
                .iter()
                .find(|d| d.key == key)
                .expect("policy district")
                .kind,
        )
    };
    let unit = |key: &str| {
        UnitType(
            r.units
                .iter()
                .find(|u| u.key == key)
                .expect("policy unit")
                .kind,
        )
    };
    let plant = || {
        Any(
            ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"]
                .map(building)
                .into(),
        )
    };
    let m = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
    let gp = |class, n| m(Player, GreatPersonFlat, GpClass(class), Add(n));
    let local_gp = |predicate, class, n| {
        m(
            City,
            GreatPersonFlat,
            predicate,
            GreatPersonPoints(class, n),
        )
    };
    let pct = |pred, production, gold, science, culture| {
        m(
            City,
            LocalYieldPercent,
            pred,
            AddYields(Y {
                production,
                gold,
                science,
                culture,
                ..Y::ZERO
            }),
        )
    };
    let flat = |p, y| m(City, YieldFlat, p, AddYields(y));
    let amenity = |p, n| m(City, Amenities, p, Add(n));
    let mut add = |key: &str, effects: Vec<ModifierDef>| {
        r.policies
            .iter_mut()
            .find(|p| p.key == key)
            .expect("stock policy")
            .modifiers
            .extend(effects);
    };
    for (key, class) in [
        ("strategos", G::General),
        ("inspiration", G::Scientist),
        ("revelation", G::Prophet),
        ("literary_tradition", G::Writer),
        ("navigation", G::Admiral),
        ("traveling_merchants", G::Merchant),
    ] {
        add(key, vec![gp(class, 2)]);
    }
    add(
        "invention",
        vec![
            gp(G::Engineer, 4),
            local_gp(building("workshop"), G::Engineer, 2),
        ],
    );
    add(
        "frescoes",
        vec![
            gp(G::Artist, 2),
            local_gp(building("museum_art"), G::Artist, 2),
        ],
    );
    add(
        "symphonies",
        vec![
            gp(G::Musician, 4),
            local_gp(building("broadcast_center"), G::Musician, 4),
        ],
    );
    add(
        "military_organization",
        vec![
            local_gp(building("armory"), G::General, 2),
            local_gp(building("military_academy"), G::General, 4),
            m(Unit, MovementAllowance, unit("great_general"), Add(2)),
        ],
    );
    add(
        "laissez_faire",
        vec![
            local_gp(building("bank"), G::Merchant, 2),
            local_gp(building("stock_exchange"), G::Merchant, 4),
            local_gp(building("shipyard"), G::Admiral, 2),
            local_gp(building("seaport"), G::Admiral, 4),
        ],
    );
    add(
        "nobel_prize",
        vec![
            local_gp(building("university"), G::Scientist, 2),
            local_gp(building("research_lab"), G::Scientist, 4),
            local_gp(building("factory"), G::Engineer, 2),
            local_gp(plant(), G::Engineer, 4),
        ],
    );
    add(
        "military_research",
        ["military_academy", "seaport", "renaissance_walls"]
            .map(|key| flat(building(key), Y::whole(0, 0, 0, 2, 0, 0)))
            .into(),
    );
    add(
        "third_alternative",
        [
            building("military_academy"),
            building("research_lab"),
            plant(),
        ]
        .map(|p| flat(p, Y::whole(0, 0, 4, 0, 2, 0)))
        .into(),
    );
    add(
        "colonial_taxes",
        vec![pct(ForeignContinentCity, 10, 25, 0, 0)],
    );
    add(
        "monasticism",
        vec![
            pct(district("holy_site"), 0, 0, 75, 0),
            pct(Always, 0, 0, 0, -25),
        ],
    );
    add(
        "robber_barons",
        vec![
            pct(building("factory"), 25, 0, 0, 0),
            pct(building("stock_exchange"), 0, 50, 0, 0),
            amenity(Always, -2),
        ],
    );
    add(
        "collectivism",
        vec![
            m(
                Plot,
                YieldFlat,
                Improvement(
                    r.improvements
                        .iter()
                        .find(|i| i.key == "farm")
                        .expect("farm")
                        .kind,
                ),
                AddYields(Y::whole(1, 0, 0, 0, 0, 0)),
            ),
            m(City, Housing, Always, Add(2)),
            m(
                City,
                DistrictProductionYieldPercent,
                Always,
                AddPercent(100),
            ),
            m(City, GreatPersonPointsPercent, Always, AddPercent(-50)),
        ],
    );
    // The policy checks for a local operating Stadium separately from
    // the building's regional entertainment.
    add("sports_media", vec![amenity(building("stadium"), 1)]);
    add("retainers", vec![amenity(HasGarrison, 1)]);
    add(
        "veterancy",
        [D::Encampment, D::Harbor]
            .into_iter()
            .flat_map(|role| {
                [
                    m(
                        City,
                        DistrictProductionPercent,
                        ProducingDistrict(role),
                        AddPercent(30),
                    ),
                    m(
                        City,
                        BuildingProductionPercent,
                        ProducingBuildingIn(role),
                        AddPercent(30),
                    ),
                ]
            })
            .collect(),
    );
    add(
        "rogue_state",
        vec![
            m(
                City,
                ProjectProductionPercent,
                ProducingWeaponProject,
                AddPercent(50),
            ),
            ModifierDef::flag(crate::RuleFlag::DisableInfluence, Always),
        ],
    );
    add(
        "future_victory_science",
        vec![
            m(City, CityPower, district("spaceport"), Add(3)),
            m(
                City,
                FreeResource,
                district("spaceport"),
                ResourceGrant(
                    r.resources
                        .iter()
                        .find(|d| d.key == "aluminum")
                        .expect("aluminum")
                        .kind,
                    3,
                ),
            ),
        ],
    );
    add(
        "machiavellianism",
        vec![
            m(City, UnitProductionPercent, unit("spy"), AddPercent(50)),
            m(Player, SpyTimePercent, Always, AddPercent(-25)),
        ],
    );
    add(
        "future_victory_domination",
        vec![
            m(
                City,
                UnitProductionPercent,
                unit("giant_death_robot"),
                AddPercent(50),
            ),
            m(Unit, MovementAllowance, EnemyTerritory, Add(1)),
        ],
    );
    add(
        "disinformation_campaign",
        vec![
            m(City, DiplomaticFavor, building("broadcast_center"), Add(3)),
            pct(Always, 0, 0, -10, -10),
        ],
    );
    add(
        "future_victory_diplomatic",
        vec![m(Player, DiplomaticFavor, Always, Add(4))],
    );
    add(
        "future_counter_diplomatic",
        vec![
            m(Player, DiplomaticFavor, Always, Add(1)),
            m(Player, DiplomaticVoteRefundPercent, Always, AddPercent(50)),
        ],
    );
    add(
        "merchant_confederation",
        vec![m(
            Player,
            YieldFlat,
            Always,
            PerEnvoy(Y::whole(0, 0, 1, 0, 0, 0)),
        )],
    );
    add(
        "international_space_agency",
        vec![m(
            Player,
            LocalYieldPercent,
            Always,
            PerSuzerainty(Y {
                science: 5,
                ..Y::ZERO
            }),
        )],
    );
    add(
        "collective_activism",
        vec![m(
            Player,
            LocalYieldPercent,
            Always,
            PerSuzerainty(Y {
                culture: 5,
                ..Y::ZERO
            }),
        )],
    );
    add(
        "professional_army",
        vec![m(Player, UpgradeGoldDiscount, Always, AddPercent(50))],
    );
    add(
        "retinues",
        vec![m(Player, UpgradeResourceDiscount, Always, AddPercent(50))],
    );
    add(
        "force_modernization",
        vec![
            m(Player, UpgradeGoldDiscount, Always, AddPercent(50)),
            m(Player, UpgradeResourceDiscount, Always, AddPercent(50)),
        ],
    );
    add(
        "elite_forces",
        vec![
            m(Player, MaintenanceDiscount, Always, Add(-2)),
            m(Unit, ExperiencePercent, Always, AddPercent(100)),
        ],
    );
    add(
        "survey",
        vec![m(
            Unit,
            ExperiencePercent,
            UnitClass(U::Recon),
            AddPercent(100),
        )],
    );
    add(
        "after_action_reports",
        vec![m(Unit, ExperiencePercent, Always, AddPercent(50))],
    );
    add(
        "religious_orders",
        vec![m(Unit, TheologicalStrength, ReligiousUnit, Add(5))],
    );
    add(
        "second_strike_capability",
        vec![m(Player, WeaponMaintenanceDiscount, Always, AddPercent(50))],
    );
    // Expansion1 restores the placement award after RemoveData. The
    // Expansion2 district yields apply separately once the site opens.
    add(
        "public_transport",
        vec![
            m(
                City,
                DistrictPlacementGoldPerAppeal,
                All(vec![
                    ProducingDistrictType(
                        r.districts
                            .iter()
                            .find(|d| d.key == "neighborhood")
                            .unwrap()
                            .kind,
                    ),
                    ReplacingImprovement(
                        r.improvements
                            .iter()
                            .find(|i| i.key == "farm")
                            .unwrap()
                            .kind,
                    ),
                ]),
                Add(100),
            ),
            m(
                City,
                DistrictYieldFlat,
                DistrictRole(D::Neighborhood),
                AddYields(Y::whole(0, 0, 1, 0, 0, 0)),
            ),
            m(
                City,
                DistrictYieldFlat,
                All(vec![DistrictRole(D::Neighborhood), AppealAtLeast(2)]),
                AddYields(Y::whole(3, 1, 0, 0, 0, 0)),
            ),
            m(
                City,
                DistrictYieldFlat,
                All(vec![DistrictRole(D::Neighborhood), AppealAtLeast(4)]),
                AddYields(Y::whole(1, 1, 0, 0, 0, 0)),
            ),
        ],
    );
    for (policy, role) in [
        ("rationalism", D::Campus),
        ("grand_opera", D::TheaterSquare),
        ("free_market", D::CommercialHub),
        ("simultaneum", D::HolySite),
    ] {
        add(
            policy,
            vec![
                m(
                    City,
                    BuildingYieldPercent,
                    All(vec![DistrictRole(role), PopulationAtLeast(15)]),
                    AddPercent(50),
                ),
                m(
                    City,
                    BuildingYieldPercent,
                    All(vec![DistrictRole(role), AdjacencyAtLeast(4)]),
                    AddPercent(50),
                ),
            ],
        );
    }

    add(
        "diplomatic_league",
        vec![m(Player, FirstEnvoyBonus, Always, Add(1))],
    );
    add(
        "containment",
        vec![m(Player, RivalEnvoyBonus, Always, Add(1))],
    );
    add(
        "nuclear_espionage",
        vec![m(Player, ExtraTechBoosts, Always, Add(1))],
    );
    add(
        "national_identity",
        vec![m(Unit, WoundPenaltyDiscount, Always, AddPercent(50))],
    );
    add(
        "civil_prestige",
        vec![
            amenity(EstablishedTitles(2), 1),
            m(City, Housing, EstablishedTitles(2), Add(2)),
        ],
    );
    add(
        "communications_office",
        vec![m(City, LoyaltyPerTitle, Always, Add(1))],
    );
    add(
        "inquisition",
        vec![
            m(Player, InquisitionCharges, Always, Add(1)),
            m(
                Unit,
                TheologicalStrength,
                All(vec![ReligiousUnit, FriendlyTerritory]),
                Add(15),
            ),
            pct(Always, 0, 0, -25, 0),
        ],
    );
    add(
        "music_censorship",
        vec![
            amenity(PopulationAtLeast(10), -1),
            ModifierDef::flag(crate::RuleFlag::BlockRockBands, Always),
        ],
    );
    add(
        "propaganda",
        vec![m(Player, WearinessPercent, Always, AddPercent(-25))],
    );
    add(
        "defense_of_motherland",
        vec![
            m(
                Player,
                WearinessPercent,
                FriendlyTerritory,
                AddPercent(-100),
            ),
            super::effects::training(U::Support, crate::Era::Modern, crate::Era::Information, 100),
        ],
    );
    for (key, kind) in [
        ("future_victory_culture", "rock_band"),
        ("future_counter_science", "spy"),
    ] {
        add(
            key,
            vec![ModifierDef::flag(
                crate::RuleFlag::UnlimitedPromotionChoices,
                unit(kind),
            )],
        );
    }
    add(
        "flower_power",
        vec![
            m(City, UnitPurchaseDiscount, Always, AddPercent(-100)),
            m(
                City,
                UnitPurchaseDiscount,
                unit("rock_band"),
                AddPercent(100),
            ),
            m(City, UnitProductionPercent, Always, AddPercent(-100)),
            m(Unit, PeaceConcertPercent, unit("rock_band"), AddPercent(50)),
        ],
    );
    let plot_discount = || m(City, PlotCostPercent, Always, AddPercent(-20));
    add("land_surveyors", vec![plot_discount()]);
    add(
        "expropriation",
        vec![
            plot_discount(),
            m(City, UnitProductionPercent, unit("settler"), AddPercent(50)),
        ],
    );
    add(
        "bastions",
        vec![
            m(City, OuterDefenseStrength, Always, Add(6)),
            m(City, RangedStrikeStrength, Always, Add(5)),
        ],
    );
    add(
        "native_conquest",
        vec![ModifierDef::grant(
            crate::Grant::KillYield {
                yield_kind: crate::RewardYield::Gold,
                percent: 50,
                earlier_era_only: true,
            },
            Always,
        )],
    );
    let combat = |pred, n| m(Combat, CombatStrength, pred, Add(n));
    add(
        "wars_of_religion",
        vec![combat(
            All(vec![Not(Box::new(ReligiousUnit)), DifferentReligion]),
            4,
        )],
    );
    // These grants select class tags. The generic melee combat role
    // also includes Warrior Monks and GDRs, which have separate tags.
    let melee = || {
        Any([
            U::Melee,
            U::Nihang,
            U::Recon,
            U::AntiCavalry,
            U::LightCavalry,
            U::HeavyCavalry,
            U::NavalMelee,
        ]
        .map(PromotionClass)
        .into())
    };
    let military = || {
        Any(vec![
            melee(),
            UnitClass(U::Ranged),
            UnitClass(U::Siege),
            UnitClass(U::NavalRanged),
            UnitClass(U::NavalRaider),
        ])
    };
    let ground_sea = || Any(vec![military(), UnitClass(U::Support)]);
    add(
        "twilight_valor",
        vec![
            combat(All(vec![CombatAttacking, melee()]), 5),
            ModifierDef::flag(crate::RuleFlag::NoForeignHealing, Always),
        ],
    );
    add(
        "finest_hour",
        vec![combat(
            All(vec![
                Any(vec![military(), UnitDomain(crate::Domain::Air)]),
                CombatNearOwned(1),
            ]),
            5,
        )],
    );
    add(
        "future_counter_domination",
        vec![combat(
            All(vec![ground_sea(), CombatInFriendlyTerritory]),
            7,
        )],
    );
    add(
        "cyber_warfare",
        vec![
            combat(
                All(vec![
                    ground_sea(),
                    OpponentEraAtLeast(crate::Era::Information),
                ]),
                10,
            ),
            ModifierDef::flag(crate::RuleFlag::DisableGrievanceDecay, Always),
        ],
    );
    use crate::WorkKind::*;
    add(
        "heritage_tourism",
        vec![m(
            City,
            WorkTourismPercent,
            Any(vec![Work(Art), Work(Artifact)]),
            AddPercent(100),
        )],
    );
    add(
        "satellite_broadcasts",
        vec![m(City, WorkTourismPercent, Work(Music), AddPercent(200))],
    );
    add(
        "future_counter_culture",
        vec![m(Player, TourismReduction, Always, AddPercent(20))],
    );
}
