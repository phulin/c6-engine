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
    let mut stock = rules.modifiers.promotion(martyr).iter();
    assert_eq!(
        stock.next().unwrap().source,
        ModifierSource::Promotion(martyr)
    );
    assert!(stock.next().is_none());

    // An independent global grant belongs in the shared flag bucket.
    data.global_modifiers
        .push(ModifierDef::flag(flag, Predicate::Always));
    let compiled = CompiledRules::new(data.clone());
    let entries = compiled.modifiers.flags(None, flag).collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].source, ModifierSource::Global);
    assert_eq!(entries[0].def.op, ModifierOp::SetFlag(flag));
    assert_eq!(
        compiled.modifiers.promotion(martyr)[0].def.op,
        ModifierOp::SetFlag(flag)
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
    let last = data.leaders.last().unwrap().leader;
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
fn source_ordinals_are_stable_across_pack_selection() {
    let catalog = crate::Content {
        monopolies: true,
        ..crate::Content::INSTALLED
    }
    .compiled()
    .modifiers
    .entries()
    .iter()
    .map(|m| ((m.source, m.ordinal), &m.def))
    .collect::<std::collections::HashMap<_, _>>();
    for mask in 0..64 {
        let rules = crate::Content {
            ethiopia: mask & 1 != 0,
            maya_gran_colombia: mask & 2 != 0,
            vietnam_kublai_khan: mask & 4 != 0,
            teddy_personas: mask & 8 != 0,
            leader_pass: mask & 16 != 0,
            monopolies: mask & 32 != 0,
            ..crate::Content::NO_EXTRA_PACKS
        }
        .compiled();
        for m in rules.modifiers.entries() {
            assert_eq!(
                catalog[&(m.source, m.ordinal)],
                &m.def,
                "{:?} {}",
                m.source,
                m.ordinal
            );
        }
    }
}
