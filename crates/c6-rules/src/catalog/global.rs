use super::*;
pub(super) fn install(r: &mut Ruleset) {
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::Amenities,
        predicate: Predicate::Always,
        op: ModifierOp::BankruptcyAmenities,
    });
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::YieldFlat,
        predicate: Predicate::Always,
        op: ModifierOp::GreatWorks,
    });
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::Amenities,
        predicate: Predicate::Always,
        op: ModifierOp::ParkAmenities,
    });
    for (support, sign) in [(true, 1), (false, -1)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::MilitaryAdvisory(support),
            op: ModifierOp::Add(5 * sign),
        });
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Player,
            channel: Channel::GreatPersonPointsPercent,
            predicate: Predicate::Patronage(support),
            op: ModifierOp::AddPercent(100 * sign),
        });
    }
    for (target, channel, op) in [
        (
            TargetKind::City,
            Channel::TradeSent,
            ModifierOp::AddYields(Yields::whole(0, 0, 4, 0, 0, 0)),
        ),
        (
            TargetKind::Player,
            Channel::ForeignPressurePercent,
            ModifierOp::AddPercent(25),
        ),
        (
            TargetKind::Player,
            Channel::SpyTimePercent,
            ModifierOp::AddPercent(-50),
        ),
    ] {
        r.global_modifiers.push(ModifierDef {
            target,
            channel,
            predicate: Predicate::DominantOverPlotOwner,
            op,
        });
    }
    for (alliance, outgoing, incoming) in [
        (
            Alliance::Economic,
            Yields::whole(0, 0, 6, 0, 0, 0),
            Yields::whole(0, 0, 3, 0, 0, 0),
        ),
        (
            Alliance::Research,
            Yields::whole(0, 0, 0, 2, 0, 0),
            Yields::whole(0, 0, 0, 1, 0, 0),
        ),
        (
            Alliance::Cultural,
            Yields::whole(0, 0, 0, 0, 2, 0),
            Yields::whole(0, 0, 0, 0, 1, 0),
        ),
        (
            Alliance::Religious,
            Yields::whole(0, 0, 0, 0, 0, 2),
            Yields::whole(0, 0, 0, 0, 0, 1),
        ),
    ] {
        for (channel, y) in [
            (Channel::TradeSent, outgoing),
            (Channel::TradeReceived, incoming),
        ] {
            r.global_modifiers.push(ModifierDef {
                target: TargetKind::City,
                channel,
                predicate: Predicate::Alliance(alliance),
                op: ModifierOp::AddYields(y),
            });
        }
    }
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Combat,
        channel: Channel::CombatStrength,
        predicate: Predicate::CommonMilitaryEnemy,
        op: ModifierOp::Add(5),
    });
    r.global_modifiers.extend([
        ModifierDef {
            target: TargetKind::City,
            channel: Channel::UnitProductionPercent,
            predicate: Predicate::MilitaryAllianceProduction,
            op: ModifierOp::AddPercent(15),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::GreatPersonPointsFlat,
            predicate: Predicate::CulturalAllianceRoute,
            op: ModifierOp::Add(1),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::LocalYieldPercent,
            predicate: Predicate::SharedResearch,
            op: ModifierOp::AddYields(Yields {
                science: 10,
                ..Yields::ZERO
            }),
        },
    ]);
    for (age, percent) in [(Age::Dark, -50), (Age::Golden, 50), (Age::Heroic, 50)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Player,
            channel: Channel::CitizenPressurePercent,
            predicate: Predicate::Age(age),
            op: ModifierOp::AddPercent(percent),
        });
    }
    for (dedication, channel) in [
        (Dedication::FreeInquiry, Channel::EurekaPercent),
        (Dedication::PenBrushAndVoice, Channel::InspirationPercent),
    ] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Player,
            channel,
            predicate: Predicate::GoldenDedication(dedication),
            op: ModifierOp::AddPercent(10),
        });
    }
    for (dedication, unit) in [
        (Dedication::Monumentality, Predicate::Builder),
        (
            Dedication::ExodusOfTheEvangelists,
            Predicate::SpreadsReligion,
        ),
    ] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Unit,
            channel: Channel::MovementAllowance,
            predicate: Predicate::All(vec![Predicate::GoldenDedication(dedication), unit]),
            op: ModifierOp::Add(2),
        });
    }
    // GS LoyaltyLevels. The highest band (76..=100) has no penalty.
    for (min, max, yield_pct, growth_pct) in
        [(0, 25, -100, -100), (26, 50, -50, -75), (51, 75, -25, -25)]
    {
        for (channel, percent) in [
            (Channel::YieldPercent, yield_pct),
            (Channel::GrowthPercent, growth_pct),
        ] {
            r.global_modifiers.push(ModifierDef {
                target: TargetKind::City,
                channel,
                predicate: Predicate::CityLoyalty { min, max },
                op: ModifierOp::AddPercent(percent),
            });
        }
    }
}
