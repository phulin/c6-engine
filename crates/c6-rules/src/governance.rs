//! Government slots, influence, policy availability and recurring effects.
//! Preserve the original seven policy and four government IDs.
mod bonuses;
mod cards;
mod governments;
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
    #[rustfmt::skip]
    let governments = [
        ("chiefdom", "Chiefdom", "", [1, 1, 0, 0], 0, 1, 100, 1, 0),
        ("autocracy", "Autocracy", "political_philosophy", [1, 1, 1, 1], 1, 3, 100, 1, 1),
        ("oligarchy", "Oligarchy", "political_philosophy", [2, 1, 0, 1], 1, 3, 100, 1, 1),
        ("classical_republic", "Classical Republic", "political_philosophy", [0, 2, 1, 1], 1, 3, 100, 1, 1),
        ("monarchy", "Monarchy", "divine_right", [2, 1, 1, 2], 2, 5, 150, 2, 2),
        ("theocracy", "Theocracy", "reformed_church", [2, 2, 1, 1], 2, 5, 150, 2, 2),
        ("merchant_republic", "Merchant Republic", "exploration", [1, 2, 2, 1], 2, 5, 150, 2, 2),
        ("fascism", "Fascism", "totalitarianism", [4, 1, 1, 2], 3, 7, 200, 3, 3),
        ("communism", "Communism", "class_struggle", [3, 3, 1, 1], 3, 7, 200, 3, 3),
        ("democracy", "Democracy", "suffrage", [1, 3, 2, 2], 3, 7, 200, 3, 3),
        ("corporate_libertarianism", "Corporate Libertarianism", "corporate_libertarianism", [3, 1, 1, 5], 4, 9, 250, 4, 4),
        ("digital_democracy", "Digital Democracy", "digital_democracy", [1, 1, 3, 5], 4, 9, 250, 4, 4),
        ("synthetic_technocracy", "Synthetic Technocracy", "synthetic_technocracy", [1, 3, 1, 5], 4, 9, 250, 4, 4),
    ];
    // Slots are military, economic, diplomatic and wildcard, in that order.
    for (key, name, unlock, slots, tier, influence, influence_threshold, envoys, favor) in
        governments
    {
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
            modifiers: governments::active(key, &r.buildings),
        });
    }
    use PolicyRestriction::{DarkAge, Government, Legacy, None as Standard};
    // ID order. Each row gives the key, name, slot, unlock, obsoleting civics and restriction.
    #[rustfmt::skip]
    let policies: [(_, _, _, _, &[&str], _); _] = [
        ("discipline", "Discipline", Military, "code_of_laws", &["colonialism"], Standard),
        ("urban_planning", "Urban Planning", Economic, "code_of_laws", &["the_enlightenment"], Standard),
        ("god_king", "God King", Economic, "code_of_laws", &["theology"], Standard),
        ("agoge", "Agoge", Military, "craftsmanship", &["feudalism"], Standard),
        ("colonization", "Colonization", Economic, "early_empire", &["scorched_earth"], Standard),
        ("conscription", "Conscription", Military, "state_workforce", &["mobilization"], Standard),
        ("oligarchic_legacy", "Oligarchic Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Oligarchy)),
        ("survey", "Survey", Military, "code_of_laws", &["colonialism"], Standard),
        ("ilkum", "Ilkum", Economic, "craftsmanship", &["feudalism"], Standard),
        ("caravansaries", "Caravansaries", Economic, "foreign_trade", &["mercantilism"], Standard),
        ("maritime_industries", "Maritime Industries", Military, "foreign_trade", &["exploration", "cold_war"], Standard),
        ("maneuver", "Maneuver", Military, "military_tradition", &["divine_right", "ideology"], Standard),
        ("strategos", "Strategos", GreatPerson, "military_tradition", &["scorched_earth"], Standard),
        ("corvee", "Corvee", Economic, "state_workforce", &["divine_right", "civil_engineering"], Standard),
        ("land_surveyors", "Land Surveyors", Economic, "early_empire", &["scorched_earth"], Standard),
        ("inspiration", "Inspiration", GreatPerson, "mysticism", &["nuclear_program"], Standard),
        ("revelation", "Revelation", GreatPerson, "mysticism", &["humanism"], Standard),
        ("insulae", "Insulae", Economic, "games_and_recreation", &["medieval_faires"], Standard),
        ("charismatic_leader", "Charismatic Leader", Diplomatic, "political_philosophy", &["ideology"], Standard),
        ("diplomatic_league", "Diplomatic League", Diplomatic, "political_philosophy", &[], Standard),
        ("literary_tradition", "Literary Tradition", GreatPerson, "drama_and_poetry", &[], Standard),
        ("raid", "Raid", Military, "military_training", &["scorched_earth"], Standard),
        ("veterancy", "Veterancy", Military, "military_training", &[], Standard),
        ("bastions", "Bastions", Military, "defensive_tactics", &["civil_engineering"], Standard),
        ("limes", "Limes", Military, "defensive_tactics", &["ideology"], Standard),
        ("natural_philosophy", "Natural Philosophy", Economic, "recorded_history", &["ideology"], Standard),
        ("scripture", "Scripture", Economic, "theology", &[], Standard),
        ("naval_infrastructure", "Naval Infrastructure", Economic, "naval_tradition", &["ideology"], Standard),
        ("navigation", "Navigation", GreatPerson, "naval_tradition", &[], Standard),
        ("feudal_contract", "Feudal Contract", Military, "feudalism", &["nationalism"], Standard),
        ("serfdom", "Serfdom", Economic, "feudalism", &["civil_engineering"], Standard),
        ("retainers", "Retainers", Military, "civil_service", &["mass_media"], Standard),
        ("meritocracy", "Meritocracy", Economic, "civil_service", &[], PolicyRestriction::Removed),
        ("sack", "Sack", Military, "mercenaries", &["scorched_earth"], PolicyRestriction::Removed),
        ("professional_army", "Professional Army", Military, "mercenaries", &["urbanization"], Standard),
        ("trade_confederation", "Trade Confederation", Economic, "mercenaries", &["capitalism"], Standard),
        ("merchant_confederation", "Merchant Confederation", Diplomatic, "medieval_faires", &[], Standard),
        ("aesthetics", "Aesthetics", Economic, "medieval_faires", &["professional_sports"], Standard),
        ("medina_quarter", "Medina Quarter", Economic, "medieval_faires", &["suffrage"], Standard),
        ("craftsmen", "Craftsmen", Military, "guilds", &["ideology"], Standard),
        ("town_charters", "Town Charters", Economic, "guilds", &["ideology"], Standard),
        ("traveling_merchants", "Traveling Merchants", GreatPerson, "guilds", &["capitalism"], Standard),
        ("chivalry", "Chivalry", Military, "divine_right", &["ideology"], Standard),
        ("gothic_architecture", "Gothic Architecture", Economic, "divine_right", &["civil_engineering"], Standard),
        ("press_gangs", "Press Gangs", Military, "exploration", &["cold_war"], Standard),
        ("colonial_offices", "Colonial Offices", Diplomatic, "exploration", &[], Standard),
        ("invention", "Invention", GreatPerson, "humanism", &[], Standard),
        ("frescoes", "Frescoes", GreatPerson, "humanism", &[], Standard),
        ("machiavellianism", "Machiavellianism", Diplomatic, "diplomatic_service", &[], Standard),
        ("wars_of_religion", "Wars Of Religion", Military, "reformed_church", &[], Standard),
        ("religious_orders", "Religious Orders", Economic, "reformed_church", &[], Standard),
        ("simultaneum", "Simultaneum", Economic, "reformed_church", &[], Standard),
        ("logistics", "Logistics", Military, "mercantilism", &[], Standard),
        ("triangular_trade", "Triangular Trade", Economic, "mercantilism", &["globalization"], Standard),
        ("rationalism", "Rationalism", Economic, "the_enlightenment", &[], Standard),
        ("free_market", "Free Market", Economic, "the_enlightenment", &[], Standard),
        ("liberalism", "Liberalism", Economic, "the_enlightenment", &[], Standard),
        ("native_conquest", "Native Conquest", Military, "colonialism", &[], Standard),
        ("colonial_taxes", "Colonial Taxes", Diplomatic, "colonialism", &[], Standard),
        ("raj", "Raj", Diplomatic, "colonialism", &[], Standard),
        ("public_works", "Public Works", Economic, "civil_engineering", &[], Standard),
        ("skyscrapers", "Skyscrapers", Economic, "civil_engineering", &[], Standard),
        ("grande_armee", "Grande Armee", Military, "nationalism", &["rapid_deployment"], Standard),
        ("national_identity", "National Identity", Military, "nationalism", &[], Standard),
        ("grand_opera", "Grand Opera", Economic, "opera_ballet", &[], Standard),
        ("symphonies", "Symphonies", GreatPerson, "opera_ballet", &[], Standard),
        ("public_transport", "Public Transport", Economic, "urbanization", &[], Standard),
        ("total_war", "Total War", Military, "scorched_earth", &[], Standard),
        ("expropriation", "Expropriation", Economic, "scorched_earth", &[], Standard),
        ("military_organization", "Military Organization", GreatPerson, "scorched_earth", &[], Standard),
        ("military_research", "Military Research", Military, "urbanization", &["space_race"], Standard),
        ("resource_management", "Resource Management", Military, "conservation", &[], Standard),
        ("propaganda", "Propaganda", Military, "mass_media", &[], Standard),
        ("levee_en_masse", "Levee En Masse", Military, "mobilization", &[], Standard),
        ("laissez_faire", "Laissez Faire", GreatPerson, "capitalism", &[], Standard),
        ("market_economy", "Market Economy", Economic, "capitalism", &[], Standard),
        ("nobel_prize", "Nobel Prize", GreatPerson, "nuclear_program", &[], Standard),
        ("nuclear_espionage", "Nuclear Espionage", Diplomatic, "nuclear_program", &[], Standard),
        ("police_state", "Police State", Diplomatic, "ideology", &[], PolicyRestriction::Removed),
        ("economic_union", "Economic Union", Economic, "ideology", &[], Standard),
        ("finest_hour", "Finest Hour", Wildcard, "suffrage", &[], Government(GovernmentKind::Democracy)),
        ("arsenal_of_democracy", "Arsenal Of Democracy", Diplomatic, "suffrage", &[], PolicyRestriction::Removed),
        ("new_deal", "New Deal", Economic, "suffrage", &[], Government(GovernmentKind::Democracy)),
        ("lightning_warfare", "Lightning Warfare", Military, "ideology", &[], Standard),
        ("third_alternative", "Third Alternative", Military, "totalitarianism", &[], Government(GovernmentKind::Fascism)),
        ("martial_law", "Martial Law", Wildcard, "totalitarianism", &[], Government(GovernmentKind::Fascism)),
        ("gunboat_diplomacy", "Gunboat Diplomacy", Diplomatic, "ideology", &[], Standard),
        ("five_year_plan", "Five Year Plan", Economic, "ideology", &[], Standard),
        ("collectivization", "Collectivization", Economic, "class_struggle", &[], Government(GovernmentKind::Communism)),
        ("patriotic_war", "Patriotic War", Military, "class_struggle", &[], PolicyRestriction::Removed),
        ("defense_of_motherland", "Defense Of Motherland", Wildcard, "class_struggle", &[], Government(GovernmentKind::Communism)),
        ("cryptography", "Cryptography", Diplomatic, "cold_war", &[], Standard),
        ("international_waters", "International Waters", Military, "cold_war", &[], Standard),
        ("containment", "Containment", Diplomatic, "cold_war", &[], Standard),
        ("heritage_tourism", "Heritage Tourism", Economic, "cultural_heritage", &[], Standard),
        ("sports_media", "Sports Media", Economic, "professional_sports", &[], Standard),
        ("military_first", "Military First", Military, "rapid_deployment", &[], Standard),
        ("satellite_broadcasts", "Satellite Broadcasts", Economic, "space_race", &[], Standard),
        ("integrated_space_cell", "Integrated Space Cell", Military, "space_race", &[], Standard),
        ("strategic_air_force", "Strategic Air Force", Military, "globalization", &[], Standard),
        ("ecommerce", "Ecommerce", Economic, "globalization", &[], Standard),
        ("international_space_agency", "International Space Agency", Diplomatic, "globalization", &[], Standard),
        ("online_communities", "Online Communities", Economic, "social_media", &[], Standard),
        ("collective_activism", "Collective Activism", Diplomatic, "social_media", &[], Standard),
        ("limitanei", "Limitanei", Military, "early_empire", &[], Standard),
        ("praetorium", "Praetorium", Diplomatic, "recorded_history", &["social_media"], Standard),
        ("civil_prestige", "Civil Prestige", Economic, "civil_service", &[], Standard),
        ("wisselbanken", "Wisselbanken", Diplomatic, "diplomatic_service", &[], Standard),
        ("second_strike_capability", "Second Strike Capability", Military, "cold_war", &[], Standard),
        ("after_action_reports", "After Action Reports", Military, "rapid_deployment", &[], Standard),
        ("communications_office", "Communications Office", Diplomatic, "social_media", &[], Standard),
        ("monasticism", "Monasticism", Wildcard, "", &[], DarkAge(Era::Classical, Era::Medieval)),
        ("twilight_valor", "Twilight Valor", Wildcard, "", &[], DarkAge(Era::Classical, Era::Renaissance)),
        ("inquisition", "Inquisition", Wildcard, "", &[], DarkAge(Era::Classical, Era::Renaissance)),
        ("isolationism", "Isolationism", Wildcard, "", &[], DarkAge(Era::Classical, Era::Industrial)),
        ("letters_of_marque", "Letters Of Marque", Wildcard, "", &[], DarkAge(Era::Renaissance, Era::Modern)),
        ("robber_barons", "Robber Barons", Wildcard, "", &[], DarkAge(Era::Industrial, Era::Atomic)),
        ("elite_forces", "Elite Forces", Wildcard, "", &[], DarkAge(Era::Industrial, Era::Future)),
        ("collectivism", "Collectivism", Wildcard, "", &[], DarkAge(Era::Modern, Era::Atomic)),
        ("rogue_state", "Rogue State", Wildcard, "", &[], DarkAge(Era::Atomic, Era::Future)),
        ("future_victory_science", "Future Victory Science", Wildcard, "exodus_imperative", &[], Standard),
        ("future_counter_culture", "Future Counter Culture", Wildcard, "exodus_imperative", &[], Standard),
        ("future_victory_culture", "Future Victory Culture", Wildcard, "cultural_hegemony", &[], Standard),
        ("future_counter_science", "Future Counter Science", Wildcard, "cultural_hegemony", &[], Standard),
        ("future_victory_domination", "Future Victory Domination", Wildcard, "information_warfare", &[], Standard),
        ("future_counter_diplomatic", "Future Counter Diplomatic", Wildcard, "information_warfare", &[], Standard),
        ("future_victory_diplomatic", "Future Victory Diplomatic", Wildcard, "smart_power_doctrine", &[], Standard),
        ("future_counter_domination", "Future Counter Domination", Wildcard, "smart_power_doctrine", &[], Standard),
        ("equestrian_orders", "Equestrian Orders", Military, "military_training", &[], Standard),
        ("drill_manuals", "Drill Manuals", Military, "mercantilism", &[], Standard),
        ("retinues", "Retinues", Military, "mercenaries", &["urbanization"], Standard),
        ("force_modernization", "Force Modernization", Military, "urbanization", &[], Standard),
        ("music_censorship", "Music Censorship", Diplomatic, "space_race", &[], Standard),
        ("flower_power", "Flower Power", Wildcard, "", &[], DarkAge(Era::Atomic, Era::Future)),
        ("cyber_warfare", "Cyber Warfare", Wildcard, "", &[], DarkAge(Era::Information, Era::Future)),
        ("automated_workforce", "Automated Workforce", Wildcard, "", &[], DarkAge(Era::Information, Era::Future)),
        ("disinformation_campaign", "Disinformation Campaign", Wildcard, "", &[], DarkAge(Era::Information, Era::Future)),
        ("autocratic_legacy", "Autocratic Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Autocracy)),
        ("republican_legacy", "Republican Legacy", Wildcard, "", &[], Legacy(GovernmentKind::ClassicalRepublic)),
        ("monarchic_legacy", "Monarchic Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Monarchy)),
        ("theocratic_legacy", "Theocratic Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Theocracy)),
        ("merchant_republican_legacy", "Merchant Republican Legacy", Wildcard, "", &[], Legacy(GovernmentKind::MerchantRepublic)),
        ("fascist_legacy", "Fascist Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Fascism)),
        ("communist_legacy", "Communist Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Communism)),
        ("democratic_legacy", "Democratic Legacy", Wildcard, "", &[], Legacy(GovernmentKind::Democracy)),
    ];
    for (key, name, slot, unlock, obsolete, restriction) in policies {
        let kind = PolicyKind::new(r.policies.len() as u16);
        let modifiers = match &restriction {
            PolicyRestriction::Legacy(g) => {
                governments::legacy(&r.governments[g.index()].key, &r.buildings)
            }
            _ => effects(key),
        };
        r.policies.push(PolicyDef {
            requires_available_person: match key {
                "strategos" | "military_organization" => Some(GreatPersonClass::General),
                "inspiration" => Some(GreatPersonClass::Scientist),
                "revelation" => Some(GreatPersonClass::Prophet),
                "literary_tradition" => Some(GreatPersonClass::Writer),
                "navigation" => Some(GreatPersonClass::Admiral),
                "traveling_merchants" | "laissez_faire" => Some(GreatPersonClass::Merchant),
                "invention" => Some(GreatPersonClass::Engineer),
                "frescoes" => Some(GreatPersonClass::Artist),
                "symphonies" => Some(GreatPersonClass::Musician),
                _ => None,
            },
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
    }
    bonuses::attach(r);
    cards::attach(r);
}

mod effects;
use effects::effects;
