//! Government slots, influence, policy availability and recurring effects.
//! Preserve the original seven policy and four government IDs.
use crate::*;
use c6_core::{GovernmentKind, PolicyKind, Yields};
use PolicySlotKind::*;

pub(super) fn populate(r: &mut Ruleset) {
    let civic = |key: &str| (!key.is_empty()).then(|| r.civics.iter().find(|c| c.key == key).unwrap_or_else(||panic!("missing civic {key}")).kind);
    let mut government = |key: &str, name: &str, unlock: &str, slots: [u8;4], tier, influence, influence_threshold, envoys, favor| {
        let kind = GovernmentKind::new(r.governments.len() as u16);
        let [military_slots,economic_slots,diplomatic_slots,wildcard_slots] = slots;
        r.governments.push(GovernmentDef { kind, key:key.into(), name:name.into(), prereq_civic:civic(unlock),
            military_slots, economic_slots, diplomatic_slots, wildcard_slots,
            tier, influence, influence_threshold, envoys, favor, modifiers: effects(key),
        });
    };
    // Slot counts in military, economic, diplomatic, wildcard order.
    government("chiefdom", "Chiefdom", "", [1, 1, 0, 0], 0, 1, 100, 1, 0);
    government("autocracy", "Autocracy", "political_philosophy", [1, 1, 1, 1], 1, 3, 100, 1, 1);
    government("oligarchy", "Oligarchy", "political_philosophy", [2, 1, 0, 1], 1, 3, 100, 1, 1);
    government("classical_republic", "Classical Republic", "political_philosophy", [0, 2, 1, 1], 1, 3, 100, 1, 1);
    government("monarchy", "Monarchy", "divine_right", [2, 1, 1, 2], 2, 5, 150, 2, 2);
    government("theocracy", "Theocracy", "reformed_church", [2, 2, 1, 1], 2, 5, 150, 2, 2);
    government("merchant_republic", "Merchant Republic", "exploration", [1, 2, 2, 1], 2, 5, 150, 2, 2);
    government("fascism", "Fascism", "totalitarianism", [4, 1, 1, 2], 3, 7, 200, 3, 3);
    government("communism", "Communism", "class_struggle", [3, 3, 1, 1], 3, 7, 200, 3, 3);
    government("democracy", "Democracy", "suffrage", [1, 3, 2, 2], 3, 7, 200, 3, 3);
    government("corporate_libertarianism", "Corporate Libertarianism", "corporate_libertarianism", [3, 1, 1, 5], 4, 9, 250, 4, 4);
    government("digital_democracy", "Digital Democracy", "digital_democracy", [1, 1, 3, 5], 4, 9, 250, 4, 4);
    government("synthetic_technocracy", "Synthetic Technocracy", "synthetic_technocracy", [1, 3, 1, 5], 4, 9, 250, 4, 4);

    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let mut card = |key: &str, name: &str, slot, unlock: &str, obsolete: &[&str], restriction| {
        let kind = PolicyKind::new(r.policies.len() as u16);
        let modifiers = match &restriction {
            PolicyRestriction::Legacy(g) => effects(&r.governments[g.index()].key),
            _ => effects(key),
        };
        r.policies.push(PolicyDef { kind,key:key.into(),name:name.into(),slot,prereq_civic:civic(unlock),
            obsolete_civic:obsolete.first().and_then(|c|civic(c)),
            alternate_obsolete_civic:obsolete.get(1).and_then(|c|civic(c)),restriction,modifiers });
    };
    use PolicyRestriction::{DarkAge, Government, Legacy, None as Standard};
    card("discipline", "Discipline", Military, "code_of_laws", &["colonialism"], Standard);
    card("urban_planning", "Urban Planning", Economic, "code_of_laws", &["the_enlightenment"], Standard);
    card("god_king", "God King", Economic, "code_of_laws", &["theology"], Standard);
    card("agoge", "Agoge", Military, "craftsmanship", &["feudalism"], Standard);
    card("colonization", "Colonization", Economic, "early_empire", &["scorched_earth"], Standard);
    card("conscription", "Conscription", Military, "state_workforce", &["mobilization"], Standard);
    card("oligarchic_legacy", "Oligarchic Legacy", Wildcard, "", &[], Legacy(gov("oligarchy")));
    card("survey", "Survey", Military, "code_of_laws", &["colonialism"], Standard);
    card("ilkum", "Ilkum", Economic, "craftsmanship", &["feudalism"], Standard);
    card("caravansaries", "Caravansaries", Economic, "foreign_trade", &["mercantilism"], Standard);
    card("maritime_industries", "Maritime Industries", Military, "foreign_trade", &["exploration", "cold_war"], Standard);
    card("maneuver", "Maneuver", Military, "military_tradition", &["divine_right", "ideology"], Standard);
    card("strategos", "Strategos", Wildcard, "military_tradition", &["scorched_earth"], Standard);
    card("corvee", "Corvee", Economic, "state_workforce", &["divine_right", "civil_engineering"], Standard);
    card("land_surveyors", "Land Surveyors", Economic, "early_empire", &["scorched_earth"], Standard);
    card("inspiration", "Inspiration", Wildcard, "mysticism", &["nuclear_program"], Standard);
    card("revelation", "Revelation", Wildcard, "mysticism", &["humanism"], Standard);
    card("insulae", "Insulae", Economic, "games_and_recreation", &["medieval_faires"], Standard);
    card("charismatic_leader", "Charismatic Leader", Diplomatic, "political_philosophy", &["ideology"], Standard);
    card("diplomatic_league", "Diplomatic League", Diplomatic, "political_philosophy", &[], Standard);
    card("literary_tradition", "Literary Tradition", Wildcard, "drama_and_poetry", &[], Standard);
    card("raid", "Raid", Military, "military_training", &["scorched_earth"], Standard);
    card("veterancy", "Veterancy", Military, "military_training", &[], Standard);
    card("bastions", "Bastions", Military, "defensive_tactics", &["civil_engineering"], Standard);
    card("limes", "Limes", Military, "defensive_tactics", &["ideology"], Standard);
    card("natural_philosophy", "Natural Philosophy", Economic, "recorded_history", &["ideology"], Standard);
    card("scripture", "Scripture", Economic, "theology", &[], Standard);
    card("naval_infrastructure", "Naval Infrastructure", Economic, "naval_tradition", &["ideology"], Standard);
    card("navigation", "Navigation", Wildcard, "naval_tradition", &[], Standard);
    card("feudal_contract", "Feudal Contract", Military, "feudalism", &["nationalism"], Standard);
    card("serfdom", "Serfdom", Economic, "feudalism", &["civil_engineering"], Standard);
    card("retainers", "Retainers", Military, "civil_service", &["mass_media"], Standard);
    card("meritocracy", "Meritocracy", Economic, "civil_service", &[], Standard);
    card("sack", "Sack", Military, "mercenaries", &["scorched_earth"], Standard);
    card("professional_army", "Professional Army", Military, "mercenaries", &["urbanization"], Standard);
    card("trade_confederation", "Trade Confederation", Economic, "mercenaries", &["capitalism"], Standard);
    card("merchant_confederation", "Merchant Confederation", Diplomatic, "medieval_faires", &[], Standard);
    card("aesthetics", "Aesthetics", Economic, "medieval_faires", &["professional_sports"], Standard);
    card("medina_quarter", "Medina Quarter", Economic, "medieval_faires", &["suffrage"], Standard);
    card("craftsmen", "Craftsmen", Military, "guilds", &["ideology"], Standard);
    card("town_charters", "Town Charters", Economic, "guilds", &["ideology"], Standard);
    card("traveling_merchants", "Traveling Merchants", Wildcard, "guilds", &["capitalism"], Standard);
    card("chivalry", "Chivalry", Military, "divine_right", &["ideology"], Standard);
    card("gothic_architecture", "Gothic Architecture", Economic, "divine_right", &["civil_engineering"], Standard);
    card("press_gangs", "Press Gangs", Military, "exploration", &["cold_war"], Standard);
    card("colonial_offices", "Colonial Offices", Diplomatic, "exploration", &[], Standard);
    card("invention", "Invention", Wildcard, "humanism", &[], Standard);
    card("frescoes", "Frescoes", Wildcard, "humanism", &[], Standard);
    card("machiavellianism", "Machiavellianism", Diplomatic, "diplomatic_service", &[], Standard);
    card("wars_of_religion", "Wars Of Religion", Military, "reformed_church", &[], Standard);
    card("religious_orders", "Religious Orders", Economic, "reformed_church", &[], Standard);
    card("simultaneum", "Simultaneum", Economic, "reformed_church", &[], Standard);
    card("logistics", "Logistics", Military, "mercantilism", &[], Standard);
    card("triangular_trade", "Triangular Trade", Economic, "mercantilism", &["globalization"], Standard);
    card("rationalism", "Rationalism", Economic, "the_enlightenment", &[], Standard);
    card("free_market", "Free Market", Economic, "the_enlightenment", &[], Standard);
    card("liberalism", "Liberalism", Economic, "the_enlightenment", &["suffrage"], Standard);
    card("native_conquest", "Native Conquest", Military, "colonialism", &[], Standard);
    card("colonial_taxes", "Colonial Taxes", Diplomatic, "colonialism", &[], Standard);
    card("raj", "Raj", Diplomatic, "colonialism", &[], Standard);
    card("public_works", "Public Works", Economic, "civil_engineering", &[], Standard);
    card("skyscrapers", "Skyscrapers", Economic, "civil_engineering", &[], Standard);
    card("grande_armee", "Grande Armee", Military, "nationalism", &["rapid_deployment"], Standard);
    card("national_identity", "National Identity", Military, "nationalism", &[], Standard);
    card("grand_opera", "Grand Opera", Economic, "opera_ballet", &[], Standard);
    card("symphonies", "Symphonies", Wildcard, "opera_ballet", &[], Standard);
    card("public_transport", "Public Transport", Economic, "urbanization", &[], Standard);
    card("total_war", "Total War", Military, "scorched_earth", &[], Standard);
    card("expropriation", "Expropriation", Economic, "scorched_earth", &[], Standard);
    card("military_organization", "Military Organization", Wildcard, "scorched_earth", &[], Standard);
    card("military_research", "Military Research", Military, "urbanization", &["space_race"], Standard);
    card("resource_management", "Resource Management", Military, "conservation", &[], Standard);
    card("propaganda", "Propaganda", Military, "mass_media", &[], Standard);
    card("levee_en_masse", "Levee En Masse", Military, "mobilization", &[], Standard);
    card("laissez_faire", "Laissez Faire", Wildcard, "capitalism", &[], Standard);
    card("market_economy", "Market Economy", Economic, "capitalism", &[], Standard);
    card("nobel_prize", "Nobel Prize", Wildcard, "nuclear_program", &[], Standard);
    card("nuclear_espionage", "Nuclear Espionage", Diplomatic, "nuclear_program", &[], Standard);
    card("police_state", "Police State", Diplomatic, "ideology", &[], Standard);
    card("economic_union", "Economic Union", Economic, "ideology", &[], Standard);
    card("finest_hour", "Finest Hour", Wildcard, "suffrage", &["globalization"], Government(gov("democracy")));
    card("arsenal_of_democracy", "Arsenal Of Democracy", Diplomatic, "suffrage", &[], Standard);
    card("new_deal", "New Deal", Economic, "suffrage", &[], Government(gov("democracy")));
    card("lightning_warfare", "Lightning Warfare", Military, "ideology", &[], Standard);
    card("third_alternative", "Third Alternative", Military, "totalitarianism", &[], Government(gov("fascism")));
    card("martial_law", "Martial Law", Wildcard, "totalitarianism", &[], Government(gov("fascism")));
    card("gunboat_diplomacy", "Gunboat Diplomacy", Diplomatic, "ideology", &[], Standard);
    card("five_year_plan", "Five Year Plan", Economic, "ideology", &[], Standard);
    card("collectivization", "Collectivization", Economic, "class_struggle", &[], Government(gov("communism")));
    card("patriotic_war", "Patriotic War", Military, "class_struggle", &[], Standard);
    card("defense_of_motherland", "Defense Of Motherland", Wildcard, "class_struggle", &[], Government(gov("communism")));
    card("cryptography", "Cryptography", Diplomatic, "cold_war", &[], Standard);
    card("international_waters", "International Waters", Military, "cold_war", &[], Standard);
    card("containment", "Containment", Diplomatic, "cold_war", &[], Standard);
    card("heritage_tourism", "Heritage Tourism", Economic, "cultural_heritage", &[], Standard);
    card("sports_media", "Sports Media", Economic, "professional_sports", &[], Standard);
    card("military_first", "Military First", Military, "rapid_deployment", &[], Standard);
    card("satellite_broadcasts", "Satellite Broadcasts", Economic, "space_race", &[], Standard);
    card("integrated_space_cell", "Integrated Space Cell", Military, "space_race", &[], Standard);
    card("strategic_air_force", "Strategic Air Force", Military, "globalization", &[], Standard);
    card("ecommerce", "Ecommerce", Economic, "globalization", &[], Standard);
    card("international_space_agency", "International Space Agency", Diplomatic, "globalization", &[], Standard);
    card("online_communities", "Online Communities", Economic, "social_media", &[], Standard);
    card("collective_activism", "Collective Activism", Diplomatic, "social_media", &[], Standard);
    card("limitanei", "Limitanei", Military, "early_empire", &[], Standard);
    card("praetorium", "Praetorium", Diplomatic, "recorded_history", &["social_media"], Standard);
    card("civil_prestige", "Civil Prestige", Economic, "civil_service", &[], Standard);
    card("wisselbanken", "Wisselbanken", Diplomatic, "diplomatic_service", &[], Standard);
    card("second_strike_capability", "Second Strike Capability", Military, "cold_war", &[], Standard);
    card("after_action_reports", "After Action Reports", Military, "rapid_deployment", &[], Standard);
    card("communications_office", "Communications Office", Diplomatic, "social_media", &[], Standard);
    card("monasticism", "Monasticism", Wildcard, "", &[], DarkAge(Era::Classical, Era::Medieval));
    card("twilight_valor", "Twilight Valor", Wildcard, "", &[], DarkAge(Era::Classical, Era::Renaissance));
    card("inquisition", "Inquisition", Wildcard, "", &[], DarkAge(Era::Classical, Era::Renaissance));
    card("isolationism", "Isolationism", Wildcard, "", &[], DarkAge(Era::Classical, Era::Industrial));
    card("letters_of_marque", "Letters Of Marque", Wildcard, "", &[], DarkAge(Era::Renaissance, Era::Modern));
    card("robber_barons", "Robber Barons", Wildcard, "", &[], DarkAge(Era::Industrial, Era::Atomic));
    card("elite_forces", "Elite Forces", Wildcard, "", &[], DarkAge(Era::Industrial, Era::Future));
    card("collectivism", "Collectivism", Wildcard, "", &[], DarkAge(Era::Modern, Era::Atomic));
    card("rogue_state", "Rogue State", Wildcard, "", &[], DarkAge(Era::Atomic, Era::Future));
    card("future_victory_science", "Future Victory Science", Wildcard, "exodus_imperative", &[], Standard);
    card("future_counter_culture", "Future Counter Culture", Wildcard, "exodus_imperative", &[], Standard);
    card("future_victory_culture", "Future Victory Culture", Wildcard, "cultural_hegemony", &[], Standard);
    card("future_counter_science", "Future Counter Science", Wildcard, "cultural_hegemony", &[], Standard);
    card("future_victory_domination", "Future Victory Domination", Wildcard, "information_warfare", &[], Standard);
    card("future_counter_diplomatic", "Future Counter Diplomatic", Wildcard, "information_warfare", &[], Standard);
    card("future_victory_diplomatic", "Future Victory Diplomatic", Wildcard, "smart_power_doctrine", &[], Standard);
    card("future_counter_domination", "Future Counter Domination", Wildcard, "smart_power_doctrine", &[], Standard);
    card("equestrian_orders", "Equestrian Orders", Military, "military_training", &[], Standard);
    card("drill_manuals", "Drill Manuals", Military, "mercantilism", &[], Standard);
    card("retinues", "Retinues", Military, "mercenaries", &["urbanization"], Standard);
    card("force_modernization", "Force Modernization", Military, "urbanization", &[], Standard);
    card("music_censorship", "Music Censorship", Diplomatic, "space_race", &[], Standard);
    card("flower_power", "Flower Power", Wildcard, "", &[], DarkAge(Era::Atomic, Era::Future));
    card("cyber_warfare", "Cyber Warfare", Wildcard, "", &[], DarkAge(Era::Information, Era::Future));
    card("automated_workforce", "Automated Workforce", Wildcard, "", &[], DarkAge(Era::Information, Era::Future));
    card("disinformation_campaign", "Disinformation Campaign", Wildcard, "", &[], DarkAge(Era::Information, Era::Future));
    card("autocratic_legacy", "Autocratic Legacy", Wildcard, "", &[], Legacy(gov("autocracy")));
    card("republican_legacy", "Republican Legacy", Wildcard, "", &[], Legacy(gov("classical_republic")));
    card("monarchic_legacy", "Monarchic Legacy", Wildcard, "", &[], Legacy(gov("monarchy")));
    card("theocratic_legacy", "Theocratic Legacy", Wildcard, "", &[], Legacy(gov("theocracy")));
    card("merchant_republican_legacy", "Merchant Republican Legacy", Wildcard, "", &[], Legacy(gov("merchant_republic")));
    card("fascist_legacy", "Fascist Legacy", Wildcard, "", &[], Legacy(gov("fascism")));
    card("communist_legacy", "Communist Legacy", Wildcard, "", &[], Legacy(gov("communism")));
    card("democratic_legacy", "Democratic Legacy", Wildcard, "", &[], Legacy(gov("democracy")));
    let space_sites = ["military_academy", "seaport"].map(|key| {
        Predicate::HasBuilding(r.buildings.iter().find(|b| b.key == key).unwrap().kind)
    });
    let integrated = r.policies.iter_mut().find(|p|p.key == "integrated_space_cell").unwrap();
    integrated.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::SpaceProductionPercent,
        predicate: Predicate::Any(space_sites.into()),
        op: ModifierOp::AddPercent(15),
    });
}

fn effects(key: &str) -> Vec<ModifierDef> {
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    use TargetKind::*;
    use crate::UnitClass as Class;
    let effect = |target, channel, predicate, op| ModifierDef { target, channel, predicate, op };
    let production = |condition, pct| effect(City, UnitProductionPercent, condition, AddPercent(pct));
    let infantry = |era| All(vec![UnitEraAtMost(era), Any(vec![UnitClass(Class::Melee), UnitClass(Class::AntiCavalry), UnitClass(Class::Ranged)])]);
    let cavalry = |era| All(vec![UnitEraAtMost(era), Any(vec![UnitClass(Class::LightCavalry), UnitClass(Class::HeavyCavalry)])]);
    let fleet = |era| All(vec![UnitEraAtMost(era), UnitDomain(Domain::Sea)]);
    let strength = |condition, bonus| effect(Combat, CombatStrength, condition, Add(bonus));
    let flat = |condition, yields| effect(City, YieldFlat, condition, AddYields(yields));
    let wonder = |era| effect(City, WonderProductionPercent, WonderEraAtMost(era), AddPercent(15));
    match key {
        "synthetic_technocracy" => vec![
            effect(City, ProjectProductionPercent, Always, AddPercent(30)),
            effect(City, CityPower, Always, Add(3)),
            effect(Player, TourismPercent, Always, AddPercent(-10)),
        ],
        "cryptography" => vec![effect(Player, SpyOffense, Always, Add(1)), effect(Player, SpyDefense, Always, Add(2))],
        "machiavellianism" => vec![production(UnitClass(Class::Spy), 50), effect(Player, SpyTimePercent, Always, AddPercent(-25))],
        "autocracy" => vec![flat(IsCapital, Yields::whole(1,1,1,1,1,1)), effect(City, WonderProductionPercent, Always, AddPercent(10))],
        "oligarchy" => vec![strength(Any(vec![UnitClass(Class::Melee), UnitClass(Class::AntiCavalry), UnitClass(Class::NavalMelee)]),4)],
        "classical_republic" => vec![effect(City, Amenities, SpecialtyDistricts(1), Add(1)), effect(City, Housing, SpecialtyDistricts(1), Add(1))],
        "monarchy" => vec![effect(City, BuildingProductionPercent, ProducingWalls, AddPercent(50))],
        "merchant_republic" => vec![effect(City, DistrictProductionPercent, Always, AddPercent(15))],
        "fascism" => vec![strength(Always, 5), production(Always, 50)],
        "discipline" => vec![strength(CombatVsBarbarian, 5)],
        "urban_planning" => vec![flat(Always, Yields::whole(0,1,0,0,0,0))],
        "god_king" => vec![flat(IsCapital, Yields::whole(0,0,1,0,0,1))],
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
        "conscription" => vec![effect(Player, MaintenanceDiscount, Always, Add(1))],
        "levee_en_masse" => vec![effect(Player, MaintenanceDiscount, Always, Add(2))],
        "colonization" => vec![production(Settler, 50)],
        "ilkum" => vec![production(Builder, 30)],
        "serfdom" => vec![effect(Player, BuilderCharges, Always, Add(2))],
        "public_works" => vec![production(Builder, 30), effect(Player, BuilderCharges, Always, Add(2))],
        "charismatic_leader" => vec![effect(Player, InfluencePerTurn, Always, Add(2))],
        "gunboat_diplomacy" => vec![effect(Player, InfluencePerTurn, Always, Add(4))],
        "corvee" => vec![wonder(Era::Classical)],
        "gothic_architecture" => vec![wonder(Era::Renaissance)],
        "skyscrapers" => vec![wonder(Era::Future)],
        "limes" => vec![effect(City, BuildingProductionPercent, ProducingWalls, AddPercent(100))],
        "insulae" => vec![effect(City, Housing, SpecialtyDistricts(2), Add(1))],
        "medina_quarter" => vec![effect(City, Housing, SpecialtyDistricts(3), Add(2))],
        "liberalism" => vec![effect(City, Amenities, SpecialtyDistricts(2), Add(1))],
        "new_deal" => vec![effect(City, Amenities, SpecialtyDistricts(3), Add(2)), effect(City, Housing, SpecialtyDistricts(3), Add(4))],
        "natural_philosophy" | "scripture" | "town_charters" | "naval_infrastructure" | "craftsmen" | "aesthetics" | "five_year_plan" | "economic_union" | "sports_media" => {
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
            roles.iter().map(|&role| effect(City, DistrictAdjacencyPercent, DistrictRole(role), AddPercent(100))).collect()
        }
        "praetorium" => vec![effect(City, LoyaltyPerTurn, HasGovernor, Add(2))],
        "logistics" => vec![effect(Unit, MovementAllowance, FriendlyTerritory, Add(1))],
        _ => Vec::new(),
    }
}
