use super::*;

#[test]
fn invalid_scalar_units_are_rejected_before_play() {
    use Channel::*;
    use ModifierOp::*;
    let rules = crate::stock_rules();
    for (channel, op) in [
        (GrowthPercent, Add(5)),
        (Amenities, AddPercent(5)),
        (YieldFlat, Add(10)),
        (Abilities, Add(1)),
    ] {
        let mut data = rules.rules.clone();
        data.global_modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate: Predicate::Always,
            op,
        });
        assert_eq!(
            CompiledRules::try_new(data).unwrap_err(),
            (ModifierSource::Global, channel, op)
        );
    }
}

#[test]
fn promotion_only_flags_reject_untrained_units_but_keep_leader_grants() {
    let rules = crate::stock_rules();
    let flag = RuleFlag::ScaleCliffs;
    let mut learned = c6_core::BitMask192::default();
    assert!(
        !rules
            .modifiers
            .may_grant_unit_flag(None, flag, &learned, c6_core::UnitKind::Warrior)
    );
    let entry = rules.modifiers.flags(None, flag).next().unwrap();
    let ModifierSource::Promotion(id) = entry.source else {
        panic!("promotion expected")
    };
    learned.insert(id.index());
    assert!(
        rules
            .modifiers
            .may_grant_unit_flag(None, flag, &learned, c6_core::UnitKind::Warrior)
    );
    let mut data = rules.rules.clone();
    let leader = data.leaders[0].leader;
    data.leaders[0].abilities.push(entry.def.clone());
    let compiled = CompiledRules::new(data);
    assert!(compiled.modifiers.may_grant_unit_flag(
        Some(leader),
        flag,
        &Default::default(),
        c6_core::UnitKind::Warrior
    ));
    assert!(!compiled.modifiers.may_grant_unit_flag(
        None,
        flag,
        &Default::default(),
        c6_core::UnitKind::Warrior
    ));
}

#[test]
fn flags_are_indexed_by_ability_and_checked_for_scope_even_on_leaders() {
    let rules = crate::stock_rules();
    let mut data = rules.rules.clone();
    let flag = RuleFlag::Martyr;
    // Mont St. Michel teaches Martyr permanently. Only the learned
    // promotion supplies the flag, even after the wonder changes hands.
    let martyr = data
        .wonders
        .iter()
        .find(|wonder| wonder.key == "mont_st_michel")
        .and_then(|wonder| wonder.grants_promotion)
        .expect("Mont St. Michel grants a promotion");
    let mut stock = rules.modifiers.flags(None, flag);
    assert_eq!(
        stock.next().unwrap().source,
        ModifierSource::Promotion(martyr)
    );
    assert!(stock.next().is_none());

    // Exercise the multi-source index independently of the stock grant.
    data.global_modifiers
        .push(ModifierDef::flag(flag, Predicate::Always));
    let compiled = CompiledRules::new(data.clone());
    let entries = compiled.modifiers.flags(None, flag).collect::<Vec<_>>();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|m| m.source == ModifierSource::Global));
    assert!(
        entries
            .iter()
            .any(|m| m.source == ModifierSource::Promotion(martyr))
    );
    assert!(
        entries
            .iter()
            .all(|m| m.def.op == ModifierOp::SetFlag(flag))
    );
    let mut effect = ModifierDef::flag(flag, Predicate::Always);
    effect.target = TargetKind::Player;
    let leader = &mut data.leaders[0];
    leader.abilities.push(effect);
    let source = ModifierSource::Leader(leader.leader);
    assert_eq!(
        CompiledRules::try_new(data).unwrap_err(),
        (source, Channel::Abilities, ModifierOp::SetFlag(flag))
    );
}

#[test]
fn alliance_sight_never_aliases_the_next_leaders_first_bucket() {
    use crate::Leader;
    let mut data = crate::stock_rules().rules.clone();
    let flag = RuleFlag::ShareAllianceSight;
    let last = *Leader::ALL.last().unwrap();
    data.leaders
        .iter_mut()
        .find(|d| d.leader == last)
        .unwrap()
        .abilities
        .push(ModifierDef::flag(flag, Predicate::Always));
    let rules = CompiledRules::new(data);
    for &leader in &Leader::ALL {
        let flags = rules
            .modifiers
            .flags(Some(leader), flag)
            .collect::<Vec<_>>();
        assert_eq!(
            flags.len(),
            usize::from(leader == Leader::Poundmaker || leader == last)
        );
        assert!(flags.iter().all(|m| m.def.op == ModifierOp::SetFlag(flag)));
        assert!(
            rules
                .modifiers
                .traits(Some(leader), TargetKind::Player, Channel::YieldFlat)
                .iter()
                .all(|m| m.def.channel == Channel::YieldFlat)
        );
    }
    assert_eq!(rules.modifiers.flags(None, flag).count(), 0);
}

#[test]
fn mixed_coastal_raiding_sources_keep_units_promotions_traits_and_custom_rules() {
    let rules = crate::stock_rules();
    let flag = RuleFlag::ConductCoastalRaid;
    let m = &rules.modifiers;
    let mut learned = c6_core::BitMask192::default();
    let mut inherent = false;
    let mut excluded = None;
    for u in &rules.units {
        let grants = m
            .flags(None, flag)
            .any(|f| f.source == ModifierSource::Unit(u.kind));
        assert_eq!(m.may_grant_unit_flag(None, flag, &learned, u.kind), grants);
        if grants {
            inherent = true;
        } else {
            excluded = Some(u.kind);
        }
    }
    assert!(inherent);
    let kind = excluded.unwrap();
    assert!(rules.leaders.iter().any(|l| m.may_grant_unit_flag(
        Some(l.leader),
        flag,
        &learned,
        kind
    )));
    let promotion = m
        .flags(None, flag)
        .find_map(|f| match f.source {
            ModifierSource::Promotion(id) => Some(id),
            _ => None,
        })
        .unwrap();
    learned.insert(promotion.index());
    assert!(m.may_grant_unit_flag(None, flag, &learned, kind));
    let mut custom = rules.rules.clone();
    custom
        .global_modifiers
        .push(ModifierDef::flag(flag, Predicate::Always));
    let custom = CompiledRules::new(custom);
    assert!(
        custom
            .modifiers
            .may_grant_unit_flag(None, flag, &Default::default(), kind)
    );
}
