use super::{RecruitTag, RecruitTags, TribeKind};
use crate::{Civilization, Ruleset, Unlock};
use c6_core::{ResourceKind, UnitKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClanKind {
    Open,
    Forest,
    Hills,
    PlainsRiders,
    JungleRiders,
    Chariot,
    Naval,
}

impl ClanKind {
    // Shared by all seven stock clans. Raid interval is in raw turns.
    pub const RAID_INTERVAL: u32 = 10;
    pub const RAID_CONVERSION_LOSS: u32 = 10;
    pub const DISPERSE_XP: u16 = 10;

    pub const ORDER: [Self; 7] = [
        Self::Open,
        Self::Forest,
        Self::Hills,
        Self::PlainsRiders,
        Self::JungleRiders,
        Self::Chariot,
        Self::Naval,
    ];

    // Ranged chance, reinforcement interval, raid and city attack boldness.
    pub(super) fn stats(self) -> (u32, u16, i32, i32) {
        match self {
            Self::Open => (25, 10, 15, 25),
            Self::Forest => (50, 15, 15, 20),
            Self::Hills => (15, 15, 20, 30),
            Self::PlainsRiders => (25, 20, 20, 25),
            Self::JungleRiders => (20, 20, 15, 25),
            Self::Chariot => (35, 20, 15, 25),
            Self::Naval => (35, 10, 10, 25),
        }
    }

    pub(super) fn force_family(self) -> TribeKind {
        match self {
            Self::Open | Self::Forest | Self::Hills => TribeKind::Melee,
            Self::PlainsRiders | Self::JungleRiders | Self::Chariot => TribeKind::Cavalry,
            Self::Naval => TribeKind::Naval,
        }
    }

    /// Melee, ranged, defender, support, siege, scout.
    pub fn roles(self) -> [Option<RecruitTag>; 6] {
        use RecruitTag::*;
        match self {
            Self::Open => [Melee, Ranged, AntiCavalry, LightCavalry, Siege, Recon],
            Self::Forest => [Melee, Ranged, Ranged, BatteringRam, Siege, Recon],
            Self::Hills => [Melee, AntiCavalry, Melee, Ranged, Siege, Recon],
            Self::PlainsRiders => [
                LightCavalry,
                MobileRanged,
                AntiCavalry,
                BatteringRam,
                HeavyCavalry,
                Recon,
            ],
            Self::JungleRiders => [
                LightCavalry,
                Ranged,
                Melee,
                BatteringRam,
                HeavyCavalry,
                Recon,
            ],
            Self::Chariot => [
                LightCavalry,
                HeavyChariot,
                Ranged,
                BatteringRam,
                HeavyChariot,
                Recon,
            ],
            Self::Naval => {
                return [
                    Some(NavalMelee),
                    Some(NavalRanged),
                    Some(AntiCavalry),
                    None,
                    Some(NavalRanged),
                    Some(NavalMelee),
                ];
            }
        }
        .map(Some)
    }
}

/// Only civilization traits participate in claims. Leader-only and minor
/// unlocks never enter the pool. Keep claim tags separate from CanEverTrain.
fn claim_tags(key: &str) -> RecruitTags {
    use RecruitTag::*;
    let tags: &[RecruitTag] = match key {
        "sumerian_war_cart" => &[HeavyChariot],
        "greek_hoplite" | "zulu_impi" | "sweden_carolean" => &[AntiCavalry],
        "scythian_horse_archer" => &[MobileRanged],
        "roman_legion"
        | "kongo_shield_bearer"
        | "japanese_samurai"
        | "norwegian_berserker"
        | "spanish_conquistador"
        | "french_garde_imperiale"
        | "georgian_khevsureti"
        | "maori_toa"
        | "digger"
        | "aztec_eagle_warrior"
        | "macedonian_hypaspist"
        | "babylonian_sabum_kibittum"
        | "gaul_gaesatae" => &[Melee],
        "indian_varu" | "arabian_mamluk" | "mali_mandekalu_cavalry" | "polish_hussar" => {
            &[HeavyCavalry]
        }
        "chinese_crouching_tiger"
        | "korean_hwacha"
        | "vietnamese_voi_chien"
        | "nubian_pitati"
        | "mayan_hulche" => &[Ranged],
        "english_seadog"
        | "brazilian_minas_geraes"
        | "german_uboat"
        | "de_zeven_provincien"
        | "ottoman_barbary_corsair"
        | "indonesian_jong" => &[NavalRanged],
        "russian_cossack" | "mapuche_malon_raider" | "canada_mountie" | "hungary_huszar" => {
            &[LightCavalry]
        }
        "scottish_highlander" | "cree_okihtcitaw" => &[Recon],
        "inca_warakaq" => &[Recon, Ranged],
        "phoenicia_bireme" | "portuguese_nau" => &[NavalMelee],
        "khmer_domrey" => &[Siege],
        "persian_immortal" => &[Melee, Ranged],
        _ => &[],
    };
    RecruitTags(tags.iter().fold(0, |m, &t| m | 1 << t as u8))
}

#[derive(Clone, Debug)]
pub struct ClanRules {
    pub ivory: Option<ResourceKind>,
    pub claims: Vec<(UnitKind, Civilization, RecruitTags)>,
}

impl ClanRules {
    pub(crate) fn compile(r: &Ruleset) -> Self {
        let mut claims: Vec<_> = r
            .units
            .iter()
            .filter_map(|u| {
                let tags = claim_tags(&u.key);
                if tags.0 == 0 {
                    return None;
                }
                let civ = r
                    .leaders
                    .iter()
                    .find(|l| {
                        l.unlocks
                            .iter()
                            .any(|a| matches!(a,Unlock::Unit(k,_) if *k==u.kind))
                    })?
                    .civilization;
                Some((u.kind, civ, tags))
            })
            .collect();
        claims.sort_unstable_by_key(|&(k, _, _)| r.unit(k).collection_index);
        Self {
            ivory: r
                .resources
                .iter()
                .find(|d| d.key == "ivory")
                .map(|d| d.kind),
            claims,
        }
    }
}
