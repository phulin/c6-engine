//! Government slots, influence, policy availability and recurring effects.
//! Preserve the original seven policy and four government IDs.
mod early;
mod trade;
use crate::*;
use PolicySlotKind::*;
use c6_core::{GovernmentKind, PolicyKind, Yields};

pub(super) fn populate(r: &mut Ruleset) {
    let civic = |key: &str| {
        (!key.is_empty()).then(|| {
            r.civics
                .iter()
                .find(|c| c.key == key)
                .unwrap_or_else(|| panic!("missing civic {key}"))
                .kind
        })
    };
    let mut government = |key: &str,
                          name: &str,
                          unlock: &str,
                          slots: [u8; 4],
                          tier,
                          influence,
                          influence_threshold,
                          envoys,
                          favor| {
        let kind = GovernmentKind::new(r.governments.len() as u16);
        let [
            military_slots,
            economic_slots,
            diplomatic_slots,
            wildcard_slots,
        ] = slots;
        r.governments.push(GovernmentDef {
            other_government_intolerance: if tier >= 3 { -20 } else { 0 },
            kind,
            key: key.into(),
            name: name.into(),
            prereq_civic: civic(unlock),
            military_slots,
            economic_slots,
            diplomatic_slots,
            wildcard_slots,
            tier,
            influence,
            influence_threshold,
            envoys,
            favor,
            modifiers: effects(key),
        });
    };
    // Slot counts in military, economic, diplomatic, wildcard order.
    government("chiefdom", "Chiefdom", "", [1, 1, 0, 0], 0, 1, 100, 1, 0);
    government(
        "autocracy",
        "Autocracy",
        "political_philosophy",
        [1, 1, 1, 1],
        1,
        3,
        100,
        1,
        1,
    );
    government(
        "oligarchy",
        "Oligarchy",
        "political_philosophy",
        [2, 1, 0, 1],
        1,
        3,
        100,
        1,
        1,
    );
    government(
        "classical_republic",
        "Classical Republic",
        "political_philosophy",
        [0, 2, 1, 1],
        1,
        3,
        100,
        1,
        1,
    );
    government(
        "monarchy",
        "Monarchy",
        "divine_right",
        [2, 1, 1, 2],
        2,
        5,
        150,
        2,
        2,
    );
    government(
        "theocracy",
        "Theocracy",
        "reformed_church",
        [2, 2, 1, 1],
        2,
        5,
        150,
        2,
        2,
    );
    government(
        "merchant_republic",
        "Merchant Republic",
        "exploration",
        [1, 2, 2, 1],
        2,
        5,
        150,
        2,
        2,
    );
    government(
        "fascism",
        "Fascism",
        "totalitarianism",
        [4, 1, 1, 2],
        3,
        7,
        200,
        3,
        3,
    );
    government(
        "communism",
        "Communism",
        "class_struggle",
        [3, 3, 1, 1],
        3,
        7,
        200,
        3,
        3,
    );
    government(
        "democracy",
        "Democracy",
        "suffrage",
        [1, 3, 2, 2],
        3,
        7,
        200,
        3,
        3,
    );
    government(
        "corporate_libertarianism",
        "Corporate Libertarianism",
        "corporate_libertarianism",
        [3, 1, 1, 5],
        4,
        9,
        250,
        4,
        4,
    );
    government(
        "digital_democracy",
        "Digital Democracy",
        "digital_democracy",
        [1, 1, 3, 5],
        4,
        9,
        250,
        4,
        4,
    );
    government(
        "synthetic_technocracy",
        "Synthetic Technocracy",
        "synthetic_technocracy",
        [1, 3, 1, 5],
        4,
        9,
        250,
        4,
        4,
    );

    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let mut card = |key: &str, name: &str, slot, unlock: &str, obsolete: &[&str], restriction| {
        let kind = PolicyKind::new(r.policies.len() as u16);
        let modifiers = match &restriction {
            PolicyRestriction::Legacy(g) => effects(&r.governments[g.index()].key),
            _ => effects(key),
        };
        r.policies.push(PolicyDef {
            kind,
            key: key.into(),
            name: name.into(),
            slot,
            prereq_civic: civic(unlock),
            obsolete_civic: obsolete.first().and_then(|c| civic(c)),
            alternate_obsolete_civic: obsolete.get(1).and_then(|c| civic(c)),
            restriction,
            modifiers,
        });
    };
    use PolicyRestriction::{DarkAge, Government, Legacy, None as Standard};
    early::populate(&mut card, gov);
    card(
        "propaganda",
        "Propaganda",
        Military,
        "mass_media",
        &[],
        Standard,
    );
    card(
        "levee_en_masse",
        "Levee En Masse",
        Military,
        "mobilization",
        &[],
        Standard,
    );
    card(
        "laissez_faire",
        "Laissez Faire",
        GreatPerson,
        "capitalism",
        &[],
        Standard,
    );
    card(
        "market_economy",
        "Market Economy",
        Economic,
        "capitalism",
        &[],
        Standard,
    );
    card(
        "nobel_prize",
        "Nobel Prize",
        GreatPerson,
        "nuclear_program",
        &[],
        Standard,
    );
    card(
        "nuclear_espionage",
        "Nuclear Espionage",
        Diplomatic,
        "nuclear_program",
        &[],
        Standard,
    );
    card(
        "police_state",
        "Police State",
        Diplomatic,
        "ideology",
        &[],
        PolicyRestriction::Removed,
    );
    card(
        "economic_union",
        "Economic Union",
        Economic,
        "ideology",
        &[],
        Standard,
    );
    card(
        "finest_hour",
        "Finest Hour",
        Wildcard,
        "suffrage",
        &[],
        Government(gov("democracy")),
    );
    card(
        "arsenal_of_democracy",
        "Arsenal Of Democracy",
        Diplomatic,
        "suffrage",
        &[],
        PolicyRestriction::Removed,
    );
    card(
        "new_deal",
        "New Deal",
        Economic,
        "suffrage",
        &[],
        Government(gov("democracy")),
    );
    card(
        "lightning_warfare",
        "Lightning Warfare",
        Military,
        "ideology",
        &[],
        Standard,
    );
    card(
        "third_alternative",
        "Third Alternative",
        Military,
        "totalitarianism",
        &[],
        Government(gov("fascism")),
    );
    card(
        "martial_law",
        "Martial Law",
        Wildcard,
        "totalitarianism",
        &[],
        Government(gov("fascism")),
    );
    card(
        "gunboat_diplomacy",
        "Gunboat Diplomacy",
        Diplomatic,
        "ideology",
        &[],
        Standard,
    );
    card(
        "five_year_plan",
        "Five Year Plan",
        Economic,
        "ideology",
        &[],
        Standard,
    );
    card(
        "collectivization",
        "Collectivization",
        Economic,
        "class_struggle",
        &[],
        Government(gov("communism")),
    );
    card(
        "patriotic_war",
        "Patriotic War",
        Military,
        "class_struggle",
        &[],
        PolicyRestriction::Removed,
    );
    card(
        "defense_of_motherland",
        "Defense Of Motherland",
        Wildcard,
        "class_struggle",
        &[],
        Government(gov("communism")),
    );
    card(
        "cryptography",
        "Cryptography",
        Diplomatic,
        "cold_war",
        &[],
        Standard,
    );
    card(
        "international_waters",
        "International Waters",
        Military,
        "cold_war",
        &[],
        Standard,
    );
    card(
        "containment",
        "Containment",
        Diplomatic,
        "cold_war",
        &[],
        Standard,
    );
    card(
        "heritage_tourism",
        "Heritage Tourism",
        Economic,
        "cultural_heritage",
        &[],
        Standard,
    );
    card(
        "sports_media",
        "Sports Media",
        Economic,
        "professional_sports",
        &[],
        Standard,
    );
    card(
        "military_first",
        "Military First",
        Military,
        "rapid_deployment",
        &[],
        Standard,
    );
    card(
        "satellite_broadcasts",
        "Satellite Broadcasts",
        Economic,
        "space_race",
        &[],
        Standard,
    );
    card(
        "integrated_space_cell",
        "Integrated Space Cell",
        Military,
        "space_race",
        &[],
        Standard,
    );
    card(
        "strategic_air_force",
        "Strategic Air Force",
        Military,
        "globalization",
        &[],
        Standard,
    );
    card(
        "ecommerce",
        "Ecommerce",
        Economic,
        "globalization",
        &[],
        Standard,
    );
    card(
        "international_space_agency",
        "International Space Agency",
        Diplomatic,
        "globalization",
        &[],
        Standard,
    );
    card(
        "online_communities",
        "Online Communities",
        Economic,
        "social_media",
        &[],
        Standard,
    );
    card(
        "collective_activism",
        "Collective Activism",
        Diplomatic,
        "social_media",
        &[],
        Standard,
    );
    card(
        "limitanei",
        "Limitanei",
        Military,
        "early_empire",
        &[],
        Standard,
    );
    card(
        "praetorium",
        "Praetorium",
        Diplomatic,
        "recorded_history",
        &["social_media"],
        Standard,
    );
    card(
        "civil_prestige",
        "Civil Prestige",
        Economic,
        "civil_service",
        &[],
        Standard,
    );
    card(
        "wisselbanken",
        "Wisselbanken",
        Diplomatic,
        "diplomatic_service",
        &[],
        Standard,
    );
    card(
        "second_strike_capability",
        "Second Strike Capability",
        Military,
        "cold_war",
        &[],
        Standard,
    );
    card(
        "after_action_reports",
        "After Action Reports",
        Military,
        "rapid_deployment",
        &[],
        Standard,
    );
    card(
        "communications_office",
        "Communications Office",
        Diplomatic,
        "social_media",
        &[],
        Standard,
    );
    card(
        "monasticism",
        "Monasticism",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Classical, Era::Medieval),
    );
    card(
        "twilight_valor",
        "Twilight Valor",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Classical, Era::Renaissance),
    );
    card(
        "inquisition",
        "Inquisition",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Classical, Era::Renaissance),
    );
    card(
        "isolationism",
        "Isolationism",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Classical, Era::Industrial),
    );
    card(
        "letters_of_marque",
        "Letters Of Marque",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Renaissance, Era::Modern),
    );
    card(
        "robber_barons",
        "Robber Barons",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Industrial, Era::Atomic),
    );
    card(
        "elite_forces",
        "Elite Forces",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Industrial, Era::Future),
    );
    card(
        "collectivism",
        "Collectivism",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Modern, Era::Atomic),
    );
    card(
        "rogue_state",
        "Rogue State",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Atomic, Era::Future),
    );
    card(
        "future_victory_science",
        "Future Victory Science",
        Wildcard,
        "exodus_imperative",
        &[],
        Standard,
    );
    card(
        "future_counter_culture",
        "Future Counter Culture",
        Wildcard,
        "exodus_imperative",
        &[],
        Standard,
    );
    card(
        "future_victory_culture",
        "Future Victory Culture",
        Wildcard,
        "cultural_hegemony",
        &[],
        Standard,
    );
    card(
        "future_counter_science",
        "Future Counter Science",
        Wildcard,
        "cultural_hegemony",
        &[],
        Standard,
    );
    card(
        "future_victory_domination",
        "Future Victory Domination",
        Wildcard,
        "information_warfare",
        &[],
        Standard,
    );
    card(
        "future_counter_diplomatic",
        "Future Counter Diplomatic",
        Wildcard,
        "information_warfare",
        &[],
        Standard,
    );
    card(
        "future_victory_diplomatic",
        "Future Victory Diplomatic",
        Wildcard,
        "smart_power_doctrine",
        &[],
        Standard,
    );
    card(
        "future_counter_domination",
        "Future Counter Domination",
        Wildcard,
        "smart_power_doctrine",
        &[],
        Standard,
    );
    card(
        "equestrian_orders",
        "Equestrian Orders",
        Military,
        "military_training",
        &[],
        Standard,
    );
    card(
        "drill_manuals",
        "Drill Manuals",
        Military,
        "mercantilism",
        &[],
        Standard,
    );
    card(
        "retinues",
        "Retinues",
        Military,
        "mercenaries",
        &["urbanization"],
        Standard,
    );
    card(
        "force_modernization",
        "Force Modernization",
        Military,
        "urbanization",
        &[],
        Standard,
    );
    card(
        "music_censorship",
        "Music Censorship",
        Diplomatic,
        "space_race",
        &[],
        Standard,
    );
    card(
        "flower_power",
        "Flower Power",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Atomic, Era::Future),
    );
    card(
        "cyber_warfare",
        "Cyber Warfare",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Information, Era::Future),
    );
    card(
        "automated_workforce",
        "Automated Workforce",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Information, Era::Future),
    );
    card(
        "disinformation_campaign",
        "Disinformation Campaign",
        Wildcard,
        "",
        &[],
        DarkAge(Era::Information, Era::Future),
    );
    card(
        "autocratic_legacy",
        "Autocratic Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("autocracy")),
    );
    card(
        "republican_legacy",
        "Republican Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("classical_republic")),
    );
    card(
        "monarchic_legacy",
        "Monarchic Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("monarchy")),
    );
    card(
        "theocratic_legacy",
        "Theocratic Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("theocracy")),
    );
    card(
        "merchant_republican_legacy",
        "Merchant Republican Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("merchant_republic")),
    );
    card(
        "fascist_legacy",
        "Fascist Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("fascism")),
    );
    card(
        "communist_legacy",
        "Communist Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("communism")),
    );
    card(
        "democratic_legacy",
        "Democratic Legacy",
        Wildcard,
        "",
        &[],
        Legacy(gov("democracy")),
    );
    let space_sites = ["military_academy", "seaport"]
        .map(|key| Predicate::HasBuilding(r.buildings.iter().find(|b| b.key == key).unwrap().kind));
    let integrated = r
        .policies
        .iter_mut()
        .find(|p| p.key == "integrated_space_cell")
        .unwrap();
    integrated.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::SpaceProductionPercent,
        predicate: Predicate::Any(space_sites.into()),
        op: ModifierOp::AddPercent(15),
    });
}

fn effects(key: &str) -> Vec<ModifierDef> {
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
        "serfdom" => vec![effect(Player, BuilderCharges, Always, Add(2))],
        "public_works" => vec![
            production(Builder, 30),
            effect(Player, BuilderCharges, Always, Add(2)),
        ],
        "charismatic_leader" => vec![effect(Player, InfluencePerTurn, Always, Add(2))],
        "gunboat_diplomacy" => vec![effect(Player, InfluencePerTurn, Always, Add(4))],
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
