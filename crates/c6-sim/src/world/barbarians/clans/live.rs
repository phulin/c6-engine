use crate::WorldMut;
use crate::state::{GameState, PlayerKind};
use c6_core::ResourceKind;
use c6_core::{BitMask128, EntityId, PlayerId, PlotId, TribeId, UnitKind};
use c6_rules::{
    CompiledRules, Feature, Terrain,
    barbarians::{ClanKind, RecruitTag, TribeKind, TribeName},
};

fn weights(r: &CompiledRules, s: &GameState, p: PlotId) -> [u32; 7] {
    let b = s.board();
    let mut hills = 0u32;
    let (mut woods, mut jungle, mut desert, mut horses, mut ivory) =
        (false, false, false, false, false);
    for (q, d) in b.geometry().in_radius(p, 3) {
        if b.owner(q).is_some() {
            continue;
        }
        horses |= b.resource(q) == Some(ResourceKind::Horses);
        ivory |= b.resource(q).is_some() && b.resource(q) == r.clans.ivory;
        if d <= 1 {
            woods |= b.feature(q) == Feature::Woods;
            jungle |= b.feature(q) == Feature::Rainforest;
            if b.is_hills(q) {
                hills |= 1 << b.terrain(q) as u8;
            } else {
                desert |= b.terrain(q) == Terrain::Desert;
            }
        }
    }
    // IsCoastalLand(-1) requires a passable neighbor in a water body
    // of at least OCEAN_MIN_WATER_SIZE. Ice counts toward its area.
    let coastal = b.geometry().neighbors_raw(p).into_iter().any(|q| {
        q.is_some()
            && b.is_navigable_water(q)
            && super::super::recruitment::reaches_size::<10>(b, q, |n| b.terrain(n).is_water())
    });
    // Conditions within a set intersect. The highest matching set wins,
    // so Open's five separate inverted terrain tests only all fail if
    // every hill terrain is represented.
    [
        u32::from(hills.count_ones() < 5),
        u32::from(woods),
        u32::from(hills != 0),
        5 * u32::from(horses && b.feature(p) != Feature::Woods && !jungle),
        5 * u32::from(ivory && jungle),
        5 * u32::from(horses && desert),
        3 * u32::from(coastal),
    ]
}

pub(in crate::world::barbarians) fn choose_name(
    w: &mut WorldMut<'_>,
    p: PlotId,
) -> Option<TribeName> {
    let r = w.rules();
    use super::super::recruitment::name_tribe;
    let mut weights = weights(r, w.state(), p);
    // XP2 probes FindTribeOfType before checking priority, then draws
    // again from the winning type. Even ineligible probes consume RNG.
    for (kind, weight) in ClanKind::ORDER.into_iter().zip(&mut weights) {
        if name_tribe(w, TribeKind::Clan(kind)).is_none() {
            *weight = 0;
        }
    }
    let mut roll = w.gameplay_rng().below(weights.iter().sum());
    let kind = ClanKind::ORDER
        .into_iter()
        .zip(weights)
        .find_map(|(k, v)| {
            if roll < v {
                Some(k)
            } else {
                roll -= v;
                None
            }
        })
        .unwrap_or(ClanKind::Open);
    name_tribe(w, TribeKind::Clan(kind))
}

pub(in crate::world::barbarians) fn best(
    r: &CompiledRules,
    s: &GameState,
    barb: PlayerId,
    id: TribeId,
    tag: RecruitTag,
) -> Option<UnitKind> {
    let player = s.players().get(barb)?;
    let clan = s.tribes()[id.index()].clan.unwrap_or_default();
    let techs = BitMask128(player.techs.0 | clan.stolen.0);
    let normal = r.tribe_roster.best(r, tag, techs, player.civics);
    if clan.claims.count() == 0 {
        return normal.map(|u| u.kind);
    }
    normal
        .into_iter()
        .chain(r.clans.claims.iter().filter_map(|&(k, _, tags)| {
            (clan.claims.contains(k.index()) && tags.contains(tag)).then(|| r.unit(k))
        }))
        .max_by_key(|u| (u.melee, std::cmp::Reverse(u.collection_index)))
        .map(|u| u.kind)
}

pub(super) fn steal(w: &mut WorldMut<'_>, barb: PlayerId, id: TribeId) {
    let mut clan = w.state().tribes()[id.index()].clan.unwrap();
    if clan.steal_cooldown > 0 {
        clan.steal_cooldown -= 1;
    }
    if clan.steal_cooldown <= 0 {
        let known = w.state().players().get(barb).unwrap().techs;
        let mut counts = [0u32; 128];
        for (_, p) in w
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        {
            for i in BitMask128((p.techs.0 | p.tech_boosts.0) & !known.0).iter_ones() {
                counts[i] += 1;
            }
        }
        let mut choices: Vec<_> = w
            .rules()
            .techs
            .iter()
            .filter(|t| !t.repeatable && counts[t.kind.index()] != 0)
            .map(|t| {
                (
                    t.collection_index,
                    t.kind,
                    counts[t.kind.index()] << u32::from(t.critical),
                )
            })
            .collect();
        choices.sort_unstable_by_key(|t| t.0);
        if !choices.is_empty() {
            let mut roll = w.gameplay_rng().below(choices.iter().map(|t| t.2).sum());
            for (_, tech, weight) in choices {
                if roll < weight {
                    // A previous steal stays in the pool until shared research
                    // catches up. Drawing it again still restarts the clock.
                    if !clan.stolen.contains(tech.index()) {
                        clan.stolen.insert(tech.index());
                        w.edit_tribe(id, |t| t.theft_order.push(tech));
                    }
                    let speed = w.state().game_speed();
                    let variance = speed.adjust(10) as u32;
                    clan.steal_cooldown = speed.adjust(20) - (variance / 2) as i32
                        + w.gameplay_rng().below(variance) as i32;
                    break;
                }
                roll -= weight;
            }
        }
    }
    if w.state().tribes()[id.index()].clan != Some(clan) {
        w.edit_tribe(id, |t| t.clan = Some(clan));
    }
}

fn claim_limits(r: &CompiledRules, known: BitMask128, civics: BitMask128) -> (i16, i16) {
    let (mut melee, mut ranged) = (0, 0);
    for &k in &r.clans.strength_units {
        let u = r.unit(k);
        if u.prereq_tech.is_some_and(|k| !known.contains(k.index()))
            || u.prereq_civic.is_some_and(|k| !civics.contains(k.index()))
        {
            continue;
        }
        melee = melee.max(u.melee);
        ranged = ranged.max(u.ranged);
    }
    (melee * 110 / 100, ranged * 110 / 100)
}

pub(in crate::world::barbarians) fn claims(w: &mut WorldMut<'_>, barb: PlayerId) {
    let r = w.rules();
    let Some(previous) = w.state().clan_claim_counter() else {
        return;
    };
    let count = previous + 1;
    w.set_clan_claim_counter(count);
    if count < w.state().game_speed().adjust(5) as u32 {
        return;
    }
    let mut total = 0;
    let mut tribes = Vec::new();
    for (i, t) in w.state().tribes().iter().enumerate() {
        if t.alive
            && let Some(c) = t.clan
        {
            total += 100 / (1 + c.claims.count());
            tribes.push((TribeId::from_index(i), total));
        }
    }
    if total == 0 {
        return;
    }
    let draw = w.gameplay_rng().below(total);
    let id = tribes.into_iter().find(|e| e.1 > draw).unwrap().0;
    let s = w.state();
    let t = &s.tribes()[id.index()];
    let TribeKind::Clan(kind) = t.name.kind else {
        return;
    };
    let p = s.players().get(barb).unwrap();
    let known = BitMask128(p.techs.0 | t.clan.unwrap().stolen.0);
    let (melee, ranged) = claim_limits(r, known, p.civics);
    if melee == 0 || ranged == 0 {
        return;
    }
    let mut choices = Vec::new();
    let mut sum = 0;
    for &(k, civ, tags) in &r.clans.claims {
        let u = r.unit(k);
        if u.melee > melee
            || u.ranged > ranged
            || u.era > s.world_era()
            || !kind
                .roles()
                .into_iter()
                .flatten()
                .any(|role| tags.contains(role))
            || s.players().iter().any(|(_, p)| {
                p.kind == PlayerKind::Major
                    && (p.unique_units.contains(k.index())
                        || r.leader(p.leader).is_some_and(|l| l.civilization == civ))
            })
            || s.tribes()
                .iter()
                .any(|t| t.clan.is_some_and(|c| c.claims.contains(k.index())))
        {
            continue;
        }
        sum += (melee - u.melee).max(if u.ranged > 0 { ranged - u.ranged } else { 0 }) as u32;
        choices.push((k, sum));
    }
    let Some(&last) = choices.last() else { return };
    let draw = w.gameplay_rng().below(sum);
    let (unit, _) = choices.into_iter().find(|e| e.1 > draw).unwrap_or(last);
    w.edit_tribe(id, |t| {
        t.clan.as_mut().unwrap().claims.insert(unit.index());
    });
    w.set_clan_claim_counter(0);
}

#[cfg(test)]
mod foreign_units;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{
        self,
        barbarians::scenarios::{BARB, CAMP, run, setup},
    };
    use c6_rules::{CityState, boosts::Reward, stock_rules};

    #[test]
    fn range_one_includes_the_camp_and_exhausted_names_do_not_duplicate() {
        let r = stock_rules();
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_terrain(CAMP, Terrain::Plains, true);
        w.set_feature(CAMP, Feature::Woods);
        w.set_resource(PlotId::new(108), ResourceKind::Horses);
        assert_eq!(weights(r, w.state(), CAMP), [1, 1, 1, 0, 0, 0, 0]);
        w.set_clan_claim_counter(0);
        let kind = TribeKind::Clan(ClanKind::Open);
        for number in 1..=6 {
            let p = PlotId::new(u32::from(number));
            w.place_camp(p, 1);
            w.start_tribe(p, TribeName { kind, number }).unwrap();
        }
        let calls = w.gameplay_rng().call_count();
        let chosen = choose_name(&mut w, CAMP).unwrap();
        assert_ne!(chosen.kind, kind);
        assert_eq!(w.gameplay_rng().call_count() - calls, 8);
    }

    #[test]
    fn coastal_threshold_and_independent_weights() {
        let r = stock_rules();
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_terrain(PlotId::new(104), Terrain::Desert, false);
        w.set_resource(PlotId::new(108), ResourceKind::Horses);
        w.set_feature(PlotId::new(106), Feature::Woods);
        assert_eq!(weights(r, w.state(), CAMP), [1, 1, 0, 5, 0, 5, 0]);
        w.set_feature(PlotId::new(106), Feature::Rainforest);
        w.set_resource(PlotId::new(107), r.clans.ivory.unwrap());
        w.set_terrain(PlotId::new(125), Terrain::Coast, false);
        w.set_terrain(PlotId::new(85), Terrain::Plains, true);
        for q in 126..=133 {
            w.set_terrain(PlotId::new(q), Terrain::Coast, false);
        }
        assert_eq!(weights(r, w.state(), CAMP), [1, 0, 1, 0, 5, 5, 0]);
        w.set_terrain(PlotId::new(134), Terrain::Coast, false);
        assert_eq!(weights(r, w.state(), CAMP), [1, 0, 1, 0, 5, 5, 3]);
    }

    #[test]
    fn setup_through_conversion_with_private_research_and_claims() {
        let r = stock_rules();
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let setup = world::StockSetup {
            barbarian_clans: true,
            ..Default::default()
        };
        let active = world::resolve_minors(&mut w, setup, 1, 1, true).unwrap();
        let reserved = w.state().clan_seats().to_vec();
        assert_eq!(reserved.len(), 47);
        assert!(!reserved.iter().any(|e| active.contains(&e.0)));
        w.player_mut(PlayerId::new(1))
            .unwrap()
            .trigger_boost(Reward::Eureka(c6_core::TechKind::Archery));
        let calls = w.gameplay_rng().call_count();
        run(&mut s, 1);
        let t = &s.tribes()[0];
        assert_eq!(t.name.kind, TribeKind::Clan(ClanKind::Open));
        assert_eq!(s.units().get(t.defender).unwrap().kind, UnitKind::Spearman);
        assert_eq!(s.rng().gameplay.call_count() - calls, 12);
        let clan = t.clan.unwrap();
        assert!(clan.stolen.contains(c6_core::TechKind::Archery.index()));
        assert!((15..=24).contains(&clan.steal_cooldown));
        assert!(
            !s.players()
                .get(BARB)
                .unwrap()
                .has_tech(c6_core::TechKind::Archery)
        );
        assert_eq!(
            best(r, &s, BARB, TribeId::new(0), RecruitTag::Ranged),
            Some(UnitKind::Archer)
        );
        run(&mut s, 3);
        assert_eq!(s.clan_claim_counter(), Some(4));
        run(&mut s, 1);
        assert_eq!(s.clan_claim_counter(), Some(0));
        let clan = s.tribes()[0].clan.unwrap();
        assert_eq!(clan.claims.count(), 1);
        let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.tribes()[0].clan, Some(clan));
        for turn in 6..=250 {
            s.world_mut(&mut context).set_turn(turn);
            world::barbarians::activate(
                &mut s.world_with_rules(r, &mut context),
                BARB,
                &mut vec![],
            );
            if !s.board().has_camp(CAMP) {
                break;
            }
        }

        context.verify_matches_rebuild(&s).unwrap();
        assert_eq!(s.clan_seats(), &reserved[1..]);
        let p = s
            .players()
            .get(s.city_at_plot(CAMP).unwrap().1.owner)
            .unwrap();
        assert_eq!(p.city_state, Some(reserved[0].0));
        assert!(p.highest_ranged_strength >= r.unit(UnitKind::Archer).ranged);
        assert!(!p.has_tech(c6_core::TechKind::Archery));
    }

    #[test]
    fn private_repeats_reset_theft_timer_until_shared_research_catches_up() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_clan_claim_counter(0);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Forest),
                    number: 3,
                },
            )
            .unwrap();
        let major = PlayerId::new(1);
        steal(&mut w, BARB, id);
        assert_eq!(w.state().tribes()[0].clan.unwrap().steal_cooldown, -1);
        w.player_mut(major)
            .unwrap()
            .trigger_boost(Reward::Eureka(c6_core::TechKind::Masonry));
        for _ in 0..2 {
            steal(&mut w, BARB, id);
            let t = &w.state().tribes()[0];
            assert_eq!(t.theft_order, [c6_core::TechKind::Masonry]);
            let timer = t.clan.unwrap().steal_cooldown;
            assert!((15..=24).contains(&timer));
            for _ in 1..timer {
                steal(&mut w, BARB, id);
            }
        }
        w.player_mut(major)
            .unwrap()
            .insert_tech(c6_core::TechKind::Masonry);
        world::barbarians::activate_research(&mut w, BARB);
        let calls = w.gameplay_rng().call_count();
        steal(&mut w, BARB, id);
        assert_eq!(w.gameplay_rng().call_count(), calls);
        assert_eq!(w.state().tribes()[0].clan.unwrap().steal_cooldown, 0);
        w.player_mut(major)
            .unwrap()
            .trigger_boost(Reward::Eureka(c6_core::TechKind::Currency));
        steal(&mut w, BARB, id);
        assert_eq!(
            w.state().tribes()[0].theft_order,
            [c6_core::TechKind::Masonry, c6_core::TechKind::Currency]
        );
    }

    #[test]
    fn explicit_slots_and_zero_count_do_not_request_extra_candidates() {
        for count in [0, 1] {
            let mut s = setup();
            let mut context = crate::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            let mut setup = world::StockSetup {
                barbarian_clans: true,
                ..Default::default()
            };
            if count == 1 {
                setup.minors.seats = &[Some(CityState::Hunza)];
            }
            world::resolve_minors(&mut w, setup, 1, count, true).unwrap();
            assert!(w.state().clan_seats().is_empty());
            run(&mut s, 1);
            assert_eq!(s.tribes()[0].clan.unwrap().conversion_points, -1);
            assert_eq!(s.clan_claim_counter(), Some(1));
        }
    }
}
