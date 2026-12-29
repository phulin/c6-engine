//! Barbarian Clans activation and conversion.
pub(super) mod live;
use crate::{
    lifecycle,
    movement::{ownership, placement},
};
use c6_core::{EntityId, GovernmentKind, PlayerId, TribeId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{Player, PlayerKind, WorldMut};

pub(super) fn eligible(r: &CompiledRules, w: &WorldMut<'_>, barb: PlayerId, id: TribeId) -> bool {
    let s = w.state();
    let t = &s.tribes()[id.index()];
    // Conversion validity depends on the location and available seats.
    // Only the per-turn roll, timer and theft require a living tribe.
    !s.clan_seats().is_empty()
        && s.players().slot_count() < 64
        && s.board().owner(t.camp).is_none()
        && lifecycle::settlement::site(r, s, barb, t.camp, false).is_ok()
}

pub(super) fn advance(r: &CompiledRules, w: &mut WorldMut<'_>, barb: PlayerId, id: TribeId) {
    let t = &w.state().tribes()[id.index()];
    if !t.alive {
        return;
    }
    let Some(clan) = t.clan else {
        return;
    };
    progress(r, w, barb, id, clan);
    if w.state().clan_claim_counter().is_some() {
        if !w.state().tribes()[id.index()].bribes.is_empty() {
            w.edit_tribe(id, |t| {
                t.bribes.retain_mut(|(_, turns)| {
                    *turns = turns.saturating_sub(1);
                    *turns > 0
                })
            });
        }
        live::steal(r, w, barb, id);
    }
}

fn progress(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    barb: PlayerId,
    id: TribeId,
    mut clan: c6_state::Clan,
) {
    if !eligible(r, w, barb, id) {
        if clan.conversion_points == 0 {
            return;
        }
        clan.conversion_points = 0;
    } else if w.gameplay_rng().below(100) > 50 {
        let points = clan.conversion_points;
        clan.conversion_points += ((points as f32).ln() as u32).max(1);
    } else {
        return;
    }
    w.edit_tribe(id, |t| t.clan = Some(clan));
}

// ClansManager chooses once after every living tribe has activated, using
// total conversion points as weights, including any overshoot.
pub(super) fn convert(r: &CompiledRules, ids: StockIds, w: &mut WorldMut<'_>, barb: PlayerId) {
    let threshold = w.state().game_speed().adjust(120) as u32;
    let mut total = 0;
    let mut candidates = Vec::new();
    for (i, t) in w.state().tribes().iter().enumerate() {
        let id = TribeId::from_index(i);
        if let Some(clan) = t.clan
            && clan.conversion_points >= threshold
            && eligible(r, w, barb, id)
        {
            total += clan.conversion_points;
            candidates.push((id, total));
        }
    }
    if total == 0 {
        return;
    }
    let roll = w.gameplay_rng().below(total);
    let (id, _) = candidates.into_iter().find(|&(_, end)| roll < end).unwrap();
    let t = &w.state().tribes()[id.index()];
    let plot = t.camp;
    let clan = t.clan.unwrap();
    let roles = match t.name.kind {
        c6_rules::barbarians::TribeKind::Clan(k) => k
            .roles()
            .map(|tag| tag.and_then(|tag| live::best(r, w.state(), barb, id, tag))),
        _ => clan.best_units,
    };
    let (&(identity, difficulty), rest) = w.state().clan_seats().split_first().unwrap();
    w.set_clan_seats(rest.to_vec());
    // SetStartingEra precedes city placement. No normal start package,
    // government, founder, prior discoveries or inherited barbarian techs.
    let mut p = Player::new(
        PlayerId::NONE,
        identity.name().to_owned(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::NONE,
    );
    p.city_state = Some(identity);
    p.clan_origin = Some(id);
    p.start_plot = Some(plot);
    let starting_era = w.state().world_era();
    p.era = starting_era;
    p.highest_melee_strength = 0;
    for kind in roles.into_iter().flatten() {
        let u = r.unit(kind);
        p.highest_melee_strength = p.highest_melee_strength.max(u.melee);
        p.highest_ranged_strength = p.highest_ranged_strength.max(u.ranged);
        p.highest_bombard_strength = p.highest_bombard_strength.max(u.bombard);
    }
    let owner = w.add_player(p);
    // SetStartingEra dispatches even for an Ancient start. This signal
    // precedes founding and the first activation's research-based update.
    crate::diplomacy::intelligence::gossip::era_changed(w, owner, None, starting_era);
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(difficulty));

    let mut foreign = Vec::new();
    let mut members = Vec::new();
    for (unit, u) in w.state().units().iter() {
        if u.owner == barb && u.tribe == Some(id) {
            members.push(unit);
        } else if u.plot == plot {
            foreign.push((w.state().arrival_order(unit), unit));
        }
    }
    foreign.sort_unstable();
    for (_, unit) in foreign {
        placement::expel_from_camp(r, w, unit);
    }
    w.remove_camp(r, plot);
    lifecycle::create_city(r, ids, w, owner, None, plot, identity.name().to_owned());
    for unit in members {
        ownership::change(r, w, unit, owner, ownership::Source::Clan);
    }
    // Revealed in the past is sufficient, even outside current sight.
    for n in 0..owner.index() {
        let other = PlayerId::from_index(n);
        if w.state()
            .players()
            .get(other)
            .is_some_and(|p| p.alive && p.discovered.contains(plot.index()))
        {
            crate::diplomacy::meetings::contact(r, w, other, owner, plot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scenarios::{BARB, CAMP, setup};
    use super::*;
    use c6_core::{PlotId, StockRng};
    use c6_rules::{
        CityState, Difficulty, Terrain,
        barbarians::{TribeKind, TribeName},
        stock_rules,
    };
    use c6_state::{Clan, DeltaLog};

    #[test]
    fn progress_roll_boundary_invalid_sites_and_last_slot() {
        let (r, i) = stock_rules();
        let mut s = setup();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.edit_tribe(id, |t| {
            t.clan = Some(Clan {
                conversion_points: 116,
                best_units: [Some(i.warrior); 6],
                ..Clan::default()
            })
        });
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        let roll = |v| {
            (0..)
                .map(StockRng::from_seed)
                .find(|rng| {
                    let mut r = *rng;
                    r.below(100) == v
                })
                .unwrap()
        };
        *w.gameplay_rng() = roll(50);
        advance(r, &mut w, BARB, id);
        convert(r, i, &mut w, BARB);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 116);
        *w.gameplay_rng() = roll(51);
        advance(r, &mut w, BARB, id);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 120);
        w.set_terrain(CAMP, Terrain::Coast, false);
        convert(r, i, &mut w, BARB);
        assert_eq!(w.state().clan_seats().len(), 1);
        advance(r, &mut w, BARB, id);
        assert_eq!(w.state().tribes()[0].clan.unwrap().conversion_points, 0);
        w.set_terrain(CAMP, Terrain::Grassland, false);
        let plot = PlotId::new(115);
        w.place_camp(plot, 1);
        let other = w
            .start_tribe(
                plot,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 2,
                },
            )
            .unwrap();
        for (id, points) in [(id, 120), (other, 240)] {
            w.edit_tribe(id, |t| {
                t.clan = Some(Clan {
                    conversion_points: points,
                    best_units: [Some(i.warrior); 6],
                    ..Clan::default()
                })
            });
        }
        // The major knows this site, so meeting the new minor also
        // rolls for a quest. An exhausted slot list draws nothing.
        *w.gameplay_rng() = roll(40);
        convert(r, i, &mut w, BARB);
        assert_eq!(w.gameplay_rng().call_count(), 2);
        assert!(w.state().board().has_camp(CAMP));
        assert!(w.state().city_at_plot(plot).is_some());
        advance(r, &mut w, BARB, id);
        convert(r, i, &mut w, BARB);
        assert_eq!(w.gameplay_rng().call_count(), 2);
        assert_eq!(w.state().players().slot_count(), 3);
    }

    #[test]
    fn foreign_occupants_leave_before_conversion_and_cannot_claim_clearance() {
        let (r, i) = stock_rules();
        let mut s = setup();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let major = PlayerId::new(1);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.edit_tribe(id, |t| {
            t.clan = Some(Clan {
                conversion_points: 120,
                best_units: [Some(i.warrior); 6],
                ..Clan::default()
            })
        });
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        let foreign = crate::world::spawn_unit(r, &mut w, major, i.warrior, CAMP, None);
        convert(r, i, &mut w, BARB);
        let s = w.state();
        let u = s.units().get(foreign).unwrap();
        assert!(u.movement.is_zero());
        assert!((1..=2).contains(&s.board().geometry().distance(CAMP, u.plot)));
        assert_eq!(s.players().get(major).unwrap().gold, 0);
        assert_eq!(s.tribes()[0].rampage_target, None);
        let (_, c) = s.city_at_plot(CAMP).unwrap();
        assert!(!c.has_building(i.ancient_walls));
        assert!(c.has_building(i.palace));
    }

    #[test]
    fn conversion_recomputes_personal_era_without_changing_standard_minor_starts() {
        let (r, i) = stock_rules();
        let mut s = setup();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_world_era(c6_rules::Era::Modern);
        let mut regular = Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            240,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        );
        regular.era = c6_rules::Era::Industrial;
        let initial = w.add_player(regular);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        w.edit_tribe(id, |t| {
            t.clan = Some(Clan {
                conversion_points: 120,
                best_units: [Some(i.warrior); 6],
                ..Clan::default()
            })
        });
        w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Prince)]);
        convert(r, i, &mut w, BARB);
        let owner = w.state().city_at_plot(CAMP).unwrap().1.owner;
        assert_eq!(
            w.state().players().get(owner).unwrap().clan_origin,
            Some(id)
        );
        crate::progression::grant_technology(r, &mut w, owner, i.engineering);
        for player in [initial, owner] {
            crate::progression::activate_era(r, &mut w, player);
        }
        assert_eq!(
            w.state().players().get(initial).unwrap().era,
            c6_rules::Era::Industrial
        );
        assert_eq!(
            w.state().players().get(owner).unwrap().era,
            c6_rules::Era::Classical
        );
        assert_eq!(
            w.state().board().route_tier(CAMP),
            c6_core::RouteTier::Modern
        );
    }
}
