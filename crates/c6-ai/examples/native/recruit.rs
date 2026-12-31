pub fn native_tag(tag: c6_rules::barbarians::RecruitTag) -> &'static str {
    use c6_rules::barbarians::RecruitTag::*;
    match tag {
        AntiCavalry => "CLASS_ANTI_CAVALRY",
        Recon => "CLASS_RECON",
        Melee => "CLASS_MELEE",
        Ranged => "CLASS_RANGED",
        MobileRanged => "CLASS_MOBILE_RANGED",
        LightCavalry => "CLASS_LIGHT_CAVALRY",
        HeavyCavalry => "CLASS_HEAVY_CAVALRY",
        HeavyChariot => "CLASS_HEAVY_CHARIOT",
        Siege => "CLASS_SIEGE",
        BatteringRam => "CLASS_BATTERING_RAM",
        NavalMelee => "CLASS_NAVAL_MELEE",
        NavalRanged => "CLASS_NAVAL_RANGED",
    }
}
