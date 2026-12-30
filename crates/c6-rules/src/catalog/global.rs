use super::*;
pub(super) fn espionage(r: &mut Ruleset, computers: TechKind, spy: UnitKind) {
    // TECH_GRANT_SPY adds capacity only. The Agency also creates an agent.
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: Channel::SpyCapacity,
        predicate: Predicate::HasTech(computers),
        op: ModifierOp::Add(1),
    });
    let agency = r
        .buildings
        .iter_mut()
        .find(|b| b.key == "gov_spies")
        .expect("Intelligence Agency");
    agency.free_unit = Some(spy);
    for channel in [Channel::SpyCapacity, Channel::SpyOffense] {
        agency.modifiers.push(ModifierDef {
            target: TargetKind::Player,
            channel,
            predicate: Predicate::Always,
            op: ModifierOp::Add(1),
        });
    }
}

pub(super) fn tourism(r: &mut Ruleset) {
    let printing = r.techs.iter().find(|t| t.key == "printing").unwrap().kind;
    let computers = r.techs.iter().find(|t| t.key == "computers").unwrap().kind;
    let environmentalism = r
        .civics
        .iter()
        .find(|c| c.key == "environmentalism")
        .unwrap()
        .kind;
    r.global_modifiers.extend([
        ModifierDef {
            target: TargetKind::City,
            channel: Channel::WorkTourismPercent,
            predicate: Predicate::All(vec![
                Predicate::HasTech(printing),
                Predicate::Work(WorkKind::Writing),
            ]),
            op: ModifierOp::AddPercent(100),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::TourismPercent,
            predicate: Predicate::HasTech(computers),
            op: ModifierOp::AddPercent(25),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::TourismPercent,
            predicate: Predicate::HasCivic(environmentalism),
            op: ModifierOp::AddPercent(25),
        },
    ]);
}

pub(super) fn install(r: &mut Ruleset) {
    handicaps(r);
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
    // XP2's Military Advisory B supplies Amount where promotion-class
    // attachment reads ModifierId. The empty ID is rejected, so only A
    // attaches a combat modifier.
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Combat,
        channel: Channel::CombatStrength,
        predicate: Predicate::MilitaryAdvisory(true),
        op: ModifierOp::Add(5),
    });
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: Channel::GreatPersonPointsPercent,
        predicate: Predicate::Patronage(true),
        op: ModifierOp::AddPercent(100),
    });
    r.global_modifiers.push(ModifierDef::flag(
        crate::RuleFlag::DisablePersonPoints,
        Predicate::Patronage(false),
    ));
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
    // Both XP2 endpoint calculations read the route's origin bonus.
    // These are route modifiers, absent from the ignore-path forecast.
    for (alliance, bonus) in [
        (Alliance::Economic, Yields::whole(0, 0, 4, 0, 0, 0)),
        (Alliance::Research, Yields::whole(0, 0, 0, 2, 0, 0)),
        (Alliance::Cultural, Yields::whole(0, 0, 0, 0, 2, 0)),
        (Alliance::Religious, Yields::whole(0, 0, 0, 0, 0, 2)),
    ] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::TradeRouteBonus,
            predicate: Predicate::Alliance(alliance),
            op: ModifierOp::AddYields(bonus),
        });
    }
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Player,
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
    // GS LoyaltyLevels. The highest band (76..=100) has no penalty.
    for (min, max, yield_pct, growth_pct) in
        [(0, 25, -100, -100), (26, 50, -50, -75), (51, 75, -25, -25)]
    {
        for (channel, percent) in [
            (Channel::YieldPercent, yield_pct),
            (Channel::LoyaltyGrowthPercent, growth_pct),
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

/// TRAIT_LEADER_MAJOR_CIV. LinearScaleFromDefaultHandicap measures
/// from index 2 unless a second argument supplies another difficulty.
/// The inverse low requirement excludes Warlord itself.
fn handicaps(r: &mut Ruleset) {
    use Difficulty::*;
    use ModifierOp::*;
    use Predicate::MajorHandicap;
    use TargetKind::*;
    let ai = MajorHandicap {
        human: false,
        min: Prince,
        max: Deity,
    };
    let low = MajorHandicap {
        human: true,
        min: Settler,
        max: Chieftain,
    };
    let high = MajorHandicap {
        human: true,
        min: Emperor,
        max: Deity,
    };
    let mut add = |target, channel, predicate, op| {
        r.global_modifiers.push(ModifierDef {
            target,
            channel,
            predicate,
            op,
        });
    };
    add(
        City,
        Channel::LocalYieldPercent,
        ai.clone(),
        HandicapYields {
            origin: Warlord,
            step: Yields {
                food: 0,
                production: 20,
                gold: 20,
                science: 8,
                culture: 8,
                faith: 8,
            },
        },
    );
    for (condition, origin, base, combat, xp) in
        [(ai, Warlord, -1, 1, 10), (low.clone(), Prince, 0, -1, -15)]
    {
        add(
            Player,
            Channel::CombatStrength,
            condition.clone(),
            HandicapScale {
                base,
                origin,
                step: combat,
            },
        );
        add(
            Unit,
            Channel::ExperiencePercent,
            condition,
            HandicapScale {
                base: 0,
                origin,
                step: xp,
            },
        );
    }
    add(City, Channel::MartialLawLoyalty, low, Add(7));
    add(City, Channel::MartialLawLoyalty, high, Add(-3));
}

/// MINOR_CIV_DEFAULT_TRAIT is inherited by the city-state category leaders.
/// The builder modifier is player-wide. GetUnitProductionMultiplier adds
/// that amount to the city's unit bonus before both forecasts and investment.
pub(super) fn city_states(r: &mut Ruleset) {
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    use TargetKind::*;
    r.global_modifiers.extend([
        ModifierDef {
            target: Player,
            channel: UpgradeGoldDiscount,
            predicate: CityStatePlayer,
            op: AddPercent(100),
        },
        ModifierDef {
            target: City,
            channel: LocalYieldPercent,
            predicate: CityStatePlayer,
            op: AddYields(Yields {
                production: -50,
                ..Yields::ZERO
            }),
        },
        ModifierDef {
            target: City,
            channel: UnitProductionPercent,
            predicate: All(vec![CityStatePlayer, UnitType(c6_core::UnitKind::Builder)]),
            op: AddPercent(200),
        },
        ModifierDef {
            target: City,
            channel: UnitProductionPercent,
            predicate: All(vec![
                CityStatePlayer,
                MilitaryUnit,
                Not(Box::new(CombatUnitsAtLeast(10))),
            ]),
            op: AddPercent(200),
        },
        ModifierDef {
            target: City,
            channel: DistrictProductionPercent,
            predicate: All(vec![
                CityStatePlayer,
                ProducingDistrictType(c6_core::DistrictKind::Harbor),
            ]),
            op: AddPercent(500),
        },
        ModifierDef {
            target: City,
            channel: BuildingProductionPercent,
            predicate: All(vec![CityStatePlayer, ProducingWalls]),
            op: AddPercent(200),
        },
    ]);
    for category in crate::CityStateCategory::ALL {
        r.global_modifiers.push(ModifierDef {
            target: City,
            channel: DistrictProductionPercent,
            predicate: All(vec![
                CityStateOfCategory(category),
                ProducingDistrictType(category.district()),
            ]),
            op: AddPercent(500),
        });
    }
}
