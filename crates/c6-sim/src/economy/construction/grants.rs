//! City unit grants and deployment.
use super::*;

pub(crate) fn grant_formation(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
    rank: c6_rules::MilitaryFormation,
) -> Option<UnitId> {
    grant_at_origin(rules, world, city_id, kind, None, rank)
}

/// GrantFreeUnitInCity uses the player replacement and a freshly evaluated
/// military spawn point for each unit in a batch.
pub(crate) fn grant_in_city(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
) -> bool {
    let Some(city) = world.state().cities().get(city_id) else {
        return false;
    };
    let owner = city.owner;
    let leader = world
        .state()
        .players()
        .get(owner)
        .and_then(|p| rules.leader(p.leader));
    grant_exact_in_city(rules, world, city_id, leader.map_or(kind, |l| l.unit(kind)))
}

/// GrantFreeUnitInCity with AllowUniqueOverride disabled.
pub(crate) fn grant_exact_in_city(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
) -> bool {
    grant_formation(
        rules,
        world,
        city_id,
        kind,
        c6_rules::MilitaryFormation::Single,
    )
    .is_some()
}

/// Player::Stats compares melee and ranged strength, preferring the later
/// collection entry on ties. Free units require the unlock, not stockpiles,
/// a city production prerequisite, or the absence of a successor.
pub(crate) fn grant_best_unit(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    at: PlotId,
    accepts: impl Fn(&c6_rules::UnitDef) -> bool,
) {
    let s = w.state();
    let owner = s.cities().get(city).unwrap().owner;
    let player = s.players().get(owner).unwrap();
    let Some(unit) = r
        .units
        .iter()
        .filter(|u| {
            accepts(u) && player.has_unit_prerequisites(u) && trainable_unit_type(r, player, u.kind)
        })
        .max_by_key(|u| (u.melee.max(u.ranged), u.collection_index))
    else {
        return;
    };
    grant_at_origin(
        r,
        w,
        city,
        unit.kind,
        Some(at),
        c6_rules::MilitaryFormation::Single,
    );
}

fn grant_at_origin(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
    origin: Option<PlotId>,
    rank: c6_rules::MilitaryFormation,
) -> Option<UnitId> {
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let (owner, city_plot) = (city.owner, city.plot);
    let def = rules.unit(kind);
    let promotion = world
        .state()
        .players()
        .get(owner)?
        .has_established_promotion(city_id, c6_rules::GovernorPromotion::Embrasure)
        || world
            .state()
            .ally_at_level(owner, c6_rules::Alliance::Military, 3)
            .is_some();
    if def.flags.spy {
        let mut agent = c6_state::espionage::Spy {
            station: Some(c6_state::espionage::Station {
                city: city_id,
                owner,
                assignment: None,
            }),
            ..Default::default()
        };
        agent.citizen = Some(crate::diplomacy::intelligence::citizen(
            rules, world, owner, false,
        ));
        let mut ctx = EvalContext::for_player(owner);
        ctx.target_unit_kind = Some(kind);
        if promotion
            || modifiers::has_flag(
                rules,
                world.state(),
                c6_rules::RuleFlag::FreePromotion,
                &ctx,
            )
        {
            agent.choices = crate::progression::choices::spy(rules, world, owner, kind);
        }
        world.edit_spies(owner, |spies| {
            if let Some(slot) = spies.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(agent);
            } else {
                spies.push(Some(agent));
            }
        });
        record_training(rules, world, owner, kind);
        return None;
    }
    let base = if def.domain == Domain::Air {
        let Some(base) = crate::combat::air::production_base(rules, world.state(), city_id) else {
            return None;
        };
        Some(base)
    } else {
        None
    };
    // Placement::Set with validation flags zero does not search for an
    // empty friendly slot. A completed order may temporarily stack at its
    // selected origin. This alone does not force displacement.
    let spawn_plot = match base {
        Some((_, plot)) => plot,
        None => super::super::placement::unit_origin(
            rules,
            world.state(),
            city,
            def,
            origin.unwrap_or(city_plot),
        ),
    };
    let extra_charges = if def.flags.can_improve {
        let ctx = EvalContext::for_city(owner, city_id);
        super::trained_builder_bonus(rules, world.state(), &ctx).max(0) as u8
    } else if def.flags.engineer {
        let mut ctx = EvalContext::for_city(owner, city_id);
        ctx.target_unit_kind = Some(kind);
        modifiers::sum_i32(
            rules,
            world.state(),
            TargetKind::City,
            Channel::BuilderCharges,
            &ctx,
        )
        .max(0) as u8
    } else {
        spread_bonus(rules, world.state(), city, def)
    };
    let max_mp = crate::movement::initial_movement(rules, world.state(), owner, def);
    let unit_religion = if def.tracks_religion() {
        let p = world.state().players().get(owner)?;
        Some(
            city.majority_religion()
                .or(p.religion)
                .or_else(|| crate::progression::culture::majority_religion(world.state(), p))?,
        )
    } else {
        None
    };
    let recruit = Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot: spawn_plot,
        hp: Unit::MAX_HP,
        movement: max_mp,
        movement_start: max_mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: u8::from(def.is_combat() || def.flags.theological_attack),
        charges: def.charges.saturating_add(extra_charges),
        xp: 0,
        level: 0,
        promotions: Default::default(),
        promotion_choices: None,
        formation: rank,
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        standing_order: StandingOrder::None,
        acted_this_turn: false,
        eligible_to_heal: false,
        religion: unit_religion,
    };
    let unit = world.spawn_unit(recruit);
    let mut training = c6_rules::training::TrainingFlags::default();
    if let Some(c) = world.state().cities().get(city_id) {
        for &id in &c.districts {
            if let Some(d) = world.state().districts().get(id)
                && d.completed
                && !d.pillaged
                && let Some(t) = rules.district(d.kind).training
            {
                training.train(t, def);
            }
        }
        for i in c.buildings.iter_ones() {
            let b = &rules.buildings[i];
            if let Some(t) = b.training
                && c.has_operating_building(b.kind)
            {
                training.train(t, def);
            }
        }
    }
    if training != Default::default() {
        world.edit_unit_grants(unit, |g| g.training.merge(training));
    }
    crate::progression::unit_created(rules, world, unit);
    if rank != c6_rules::MilitaryFormation::Single {
        crate::progression::ages::military::formed(rules, world, unit);
    }
    crate::traits::grant_researched_promotions(rules, world, unit);
    crate::progression::archaeology::assign(rules, world, city_id, kind, unit);
    crate::world::activate_site(rules, world, spawn_plot, Some(unit));
    if promotion {
        crate::progression::experience::promote(rules, world, unit);
    }
    if def.melee > 0 {
        world.observe_armies(owner, &[unit], false);
    }
    if def.tracks_religion()
        && let extra = religious_promotions(world.state(), owner, city_id)
        && extra > 0
    {
        world.edit_unit_grants(unit, |g| {
            g.stored_promotions = g.stored_promotions.saturating_add(extra)
        });
    }
    if matches!(
        def.promotion_class,
        c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
    ) {
        if def.promotion_class == c6_rules::UnitClass::Apostle {
            crate::progression::choices::new_unit(rules, world, unit);
        }
        crate::progression::choices::offer(rules, world, unit);
    }
    if let Some((base, _)) = base {
        world.base_aircraft(unit, base);
    }
    // UnitConstructed runs after initialization for each copy, including
    // free city grants and the second ship from naval production.
    crate::combat::history::trained(rules, world, unit);
    record_training(rules, world, owner, kind);
    Some(unit)
}

/// District completion picks an origin using the existing unit's placement,
/// including its own plot. This is distinct from a queued civilian purchase.
pub(crate) fn grant_founding(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: UnitKind,
) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let owner = c.owner;
    let p = s.players().get(owner).unwrap();
    let kind = r.leader(p.leader).map_or(kind, |l| l.unit(kind));
    let def = r.unit(kind);
    let at = s
        .units()
        .iter()
        .find_map(|(_, unit)| {
            let other = r.unit(unit.kind);
            (unit.plot == c.plot
                && other.layer_mask() == def.layer_mask()
                && other.formation == def.formation)
                .then_some(unit)
        })
        .and_then(|unit| {
            let seen = &s.players().get(unit.owner)?.discovered;
            crate::movement::placement::search(
                r,
                s,
                unit,
                1,
                seen,
                |plot| s.board().terrain(plot).is_water() == s.board().terrain(c.plot).is_water(),
                |_| false,
            )
        })
        .unwrap_or(c.plot);
    grant_at_origin(
        r,
        w,
        city,
        kind,
        Some(at),
        c6_rules::MilitaryFormation::Single,
    );
}

/// The meteor modifier grants a unit of the best available promotion
/// class in the selected city. This bypasses temporary resource shortages
/// and production costs, and attaches the fuel exemption to the new ID.
pub(crate) fn grant_meteor_unit(rules: &CompiledRules, world: &mut WorldMut<'_>, city_id: CityId) {
    let s = world.state();
    let Some(city) = s.cities().get(city_id) else {
        return;
    };
    let Some(owner) = s.players().get(city.owner) else {
        return;
    };
    let eligible = rules.units.iter().filter(|def| {
        def.promotion_class == c6_rules::UnitClass::HeavyCavalry
            && trainable_unit_type(rules, owner, def.kind)
    });
    let strength = |u: &c6_rules::UnitDef| u.melee.max(u.ranged);
    // First definition wins equal strengths. With no researched candidate
    // the effect explicitly falls back to the weakest ever-trainable one.
    let Some(def) = eligible
        .clone()
        .filter(|d| {
            d.prereq_tech.is_none_or(|k| owner.has_tech(k))
                && d.prereq_civic.is_none_or(|k| owner.has_civic(k))
        })
        .min_by_key(|d| std::cmp::Reverse(strength(d)))
        .or_else(|| eligible.min_by_key(|d| strength(d)))
    else {
        return;
    };
    if let Some(unit) = grant_formation(
        rules,
        world,
        city_id,
        def.kind,
        c6_rules::MilitaryFormation::Single,
    ) {
        world.edit_unit_grants(unit, |g| g.ignore_resource_maintenance = true);
    }
}

fn spread_bonus(
    r: &CompiledRules,
    s: &GameState,
    city: &c6_state::City,
    def: &c6_rules::UnitDef,
) -> u8 {
    if !def.flags.can_spread_religion && !def.flags.requires_inquisition {
        return 0;
    }
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    ctx.target_unit_kind = Some(def.kind);
    [TargetKind::Player, TargetKind::City]
        .into_iter()
        .map(|target| modifiers::sum_i32(r, s, target, Channel::SpreadCharges, &ctx))
        .sum::<i32>()
        .max(0) as u8
}

fn religious_promotions(s: &GameState, owner: PlayerId, city: CityId) -> u8 {
    let active = s.players().get(owner).is_some_and(|p| {
        p.has_established_promotion(city, c6_rules::GovernorPromotion::PatronSaint)
    });
    s.cities()
        .get(city)
        .unwrap()
        .inherited_religion
        .promotions
        .saturating_add(u8::from(active))
}

/// Deterministic results of a religious unit purchase. A random proposal
/// is generated only when the order executes, never while quoting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReligiousPurchase {
    pub faith_hundredths: i64,
    pub affordable: bool,
    pub plot: PlotId,
    pub religion: c6_core::ReligionId,
    /// Spread charges, or healing charges for a Guru.
    pub charges: u8,
    pub granted: c6_core::BitMask192,
    /// Choices earned at creation, including the one stored by Patron Saint.
    pub promotions: u8,
    /// Applies to the initial offer. A later offer checks patronage again.
    pub unlimited_choices: bool,
}

pub fn religious_purchase(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    city: CityId,
    kind: UnitKind,
) -> Option<ReligiousPurchase> {
    use crate::progression::choices;
    let c = s.cities().get(city)?;
    let p = s.players().get(actor)?;
    let def = r.units.get(kind.index())?;
    if c.owner != actor || def.religious_strength == 0 {
        return None;
    }
    let faith_hundredths = faith_purchase_cost_hundredths(r, s, city, kind).ok()?;
    let apostle = def.promotion_class == c6_rules::UnitClass::Apostle;
    let mut granted = c6_core::BitMask192::default();
    if apostle {
        for id in choices::wonder_promotions(r, s, actor) {
            if choices::eligible(r, def.promotion_class, &granted, id) {
                granted.insert(id.index());
            }
        }
    }
    Some(ReligiousPurchase {
        faith_hundredths,
        affordable: p.faith >= faith_hundredths,
        plot: super::super::placement::unit_origin(r, s, c, def, c.plot),
        religion: c.majority_religion()?,
        charges: def.charges.saturating_add(spread_bonus(r, s, c, def)),
        granted,
        promotions: if apostle {
            religious_promotions(s, actor, city).saturating_add(1)
        } else {
            0
        },
        unlimited_choices: apostle && choices::unlimited(r, s, actor, kind),
    })
}
