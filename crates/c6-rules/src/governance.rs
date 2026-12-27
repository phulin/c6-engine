//! Government slots, influence, policy availability and recurring effects.
//! Preserve the original seven policy and four government IDs.
mod bonuses;
mod cards;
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
            modifiers: {
                let mut m = effects(key);
                // Government flat purchase bonuses are absent from legacy cards.
                let discount = match key {
                    "theocracy" => Some(Channel::FaithPurchaseDiscount),
                    "democracy" => Some(Channel::PurchaseDiscountPercent),
                    _ => None,
                };
                if let Some(channel) = discount {
                    m.push(ModifierDef {
                        target: TargetKind::City,
                        channel,
                        predicate: Predicate::Always,
                        op: ModifierOp::AddPercent(15),
                    });
                }
                m
            },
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
    bonuses::attach(r);
    cards::attach(r);
}

mod effects;
use effects::effects;
