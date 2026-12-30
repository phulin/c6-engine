//! Standard XP2 outpost density and weighted selection. A draw consumes a
//! whole region even if the historical spacing check then vetoes the site.
use c6_core::{BitSet, EntityId, PlotId, StockRng};
use c6_rules::{Difficulty, Feature};
use crate::state::{GameState, PlayerKind};

pub(super) const SPACING: u32 = 7;
const CITY_MIN: u32 = 4;

#[derive(Clone, Debug, Default)]
pub(crate) struct CampMap {
    seen: BitSet,
    best: Vec<Vec<PlotId>>,
    weight: usize,
}

fn desired(majors: u8, land: usize, hidden: usize, active: usize, first: bool) -> usize {
    let target = 3 * majors as usize * hidden / land.max(1);
    let missing = target.saturating_sub(active);
    if first {
        missing * 33 / 100
    } else {
        missing.min(1)
    }
}

fn score(s: &GameState, p: PlotId, human_min: u32) -> Option<u32> {
    let b = s.board();
    if !b.is_passable_land(p)
        || b.owner(p).is_some()
        || b.is_flooded(p)
        || b.district(p).is_some()
        || b.wonder(p).is_some()
        || b.has_camp(p)
        || b.improvement(p).is_some()
        || b.has_goody(p)
        || b.natural_wonder(p).is_some()
        || b.resource(p).is_some()
        || s.in_park(p)
        || !matches!(
            b.feature(p),
            Feature::None
                | Feature::Woods
                | Feature::Rainforest
                | Feature::Marsh
                | Feature::VolcanicSoil
                | Feature::Floodplains
        )
    {
        return None;
    }
    let g = b.geometry();
    let mut city_score = 0;
    for (_, city) in s.cities().iter() {
        let owner = s.players().get(city.owner)?;
        if owner.kind != PlayerKind::Major {
            continue;
        }
        let distance = g.distance(p, city.plot);
        let min = if owner.human_difficulty.is_some() {
            human_min
        } else {
            CITY_MIN
        };
        if distance < min {
            return None;
        }
        if distance <= SPACING.max(human_min) {
            city_score = city_score.max(distance);
        }
    }
    // XP2's third distance is the closest historical location. With Clans
    // off every recorded location has a tribe, including dispersed ones.
    let (mut first, mut second) = (-1, -1);
    for t in s.tribes() {
        let d = g.distance(p, t.camp);
        if t.alive && d <= SPACING {
            return None;
        }
        let d = d as i32;
        if first < 0 || d < first {
            second = first;
            first = d;
        } else if second < 0 || d < second {
            second = d;
        }
    }
    Some(city_score + (2 * first + second).max(0) as u32)
}

impl CampMap {
    pub(super) fn evaluate(&mut self, s: &GameState) -> usize {
        self.weight = 0;
        let majors = s.starting_majors();
        if s.camps().len() >= 3 * majors as usize {
            return 0;
        }
        let b = s.board();
        if self.seen.len() != b.plot_count() {
            self.seen = BitSet::new(b.plot_count());
        }
        self.seen.clear();
        let living = || s.players().iter().map(|(_, p)| p).filter(|p| p.alive);
        let mut lowest = Difficulty::Prince as u32;
        // IsVisibleToPlayerOfCivLevel(FULL_CIV) excludes only tribes and
        // city-states. Free Cities have their own civilization level.
        let counts = |kind| matches!(kind, PlayerKind::Major | PlayerKind::FreeCities);
        for player in living().filter(|p| counts(p.kind)) {
            self.seen.union_with(&player.visible);
            if player.kind == PlayerKind::Major
                && let Some(d) = player.human_difficulty
            {
                lowest = lowest.min(d as u32);
            }
        }
        let human_min = CITY_MIN + Difficulty::Prince as u32 - lowest;
        let mut land = 0;
        let mut hidden = 0;
        for i in 0..b.plot_count() {
            if !b.terrain(PlotId::from_index(i)).is_water() {
                land += 1;
                hidden += usize::from(!self.seen.contains(i));
            }
        }
        let draws = desired(majors, land, hidden, s.camps().len(), s.tribes().is_empty());
        if draws == 0 {
            return 0;
        }
        for player in living().filter(|p| !counts(p.kind)) {
            self.seen.union_with(&player.visible);
        }
        let labels = b.camp_regions();
        let count = labels.iter().copied().max().unwrap_or(0);
        self.best.resize_with(usize::from(count), Vec::new);
        for row in &mut self.best {
            row.clear();
        }
        let mut top = 0;
        for (i, &region) in labels.iter().enumerate() {
            if !b.camp_region_eligible(region) || self.seen.contains(i) {
                continue;
            }
            let p = PlotId::from_index(i);
            let Some(value) = score(s, p, human_min) else {
                continue;
            };
            if value > top {
                self.weight = 0;
                top = value;
                for row in &mut self.best {
                    row.clear();
                }
            }
            if value == top {
                self.best[usize::from(region) - 1].push(p);
                self.weight += 1;
            }
        }
        draws
    }

    pub(super) fn draw(&mut self, rng: &mut StockRng) -> Option<PlotId> {
        if self.weight == 0 {
            return None;
        }
        let mut ticket = rng.below(self.weight as u32) as usize;
        for ties in &mut self.best {
            if ticket < ties.len() {
                self.weight -= ties.len();
                let plot = ties[rng.below(ties.len() as u32) as usize];
                ties.clear();
                return Some(plot);
            }
            ticket -= ties.len();
        }
        unreachable!("weight equals the remaining tied plots")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::barbarians::scenarios::{BARB, CAMP, run, setup};
    use c6_core::PlayerId;
    use c6_rules::{
        Terrain,
        barbarians::{TribeKind, TribeName},
        stock_rules,
    };
    use crate::state::Player;

    #[test]
    fn target_truncates_before_first_wave_percentage_and_then_refills_one_at_a_time() {
        assert_eq!(desired(2, 100, 66, 0, true), 0);
        assert_eq!(desired(2, 100, 67, 0, true), 1);
        assert_eq!(desired(6, 100, 100, 0, true), 5);
        assert_eq!(desired(6, 100, 100, 0, false), 1);
        assert_eq!(desired(2, 100, 66, 3, false), 0);
        assert_eq!(desired(2, 100, 67, 3, false), 1);
        assert_eq!(desired(6, 0, 0, 0, true), 0);
    }

    #[test]
    fn live_outposts_exclude_seven_tiles_and_history_counts_after_dispersal() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let start = |w: &mut crate::WorldMut<'_>, p, number| {
            w.start_tribe(
                p,
                TribeName {
                    kind: TribeKind::Melee,
                    number,
                },
            )
            .unwrap()
        };
        start(&mut w, CAMP, 1);
        let p = PlotId::new(112);
        assert_eq!(score(w.state(), p, 4), None);
        assert_eq!(score(w.state(), PlotId::new(113), 4), Some(15));
        w.remove_camp(c6_rules::stock_rules().0, CAMP);
        assert_eq!(score(w.state(), p, 4), Some(13));
        let other = PlotId::new(115);
        w.place_camp(other, 1);
        start(&mut w, other, 2);
        w.remove_camp(c6_rules::stock_rules().0, other);
        assert_eq!(score(w.state(), p, 4), Some(2 * 3 + 7));
    }

    #[test]
    fn city_scores_use_farthest_nearby_major_and_lowest_human_handicap() {
        let (r, ids) = stock_rules();
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let major = PlayerId::new(1);
        for i in [103, 114] {
            let p = PlotId::new(i);
            let uid = crate::world::spawn_unit(r, &mut w, major, ids.settler, p, None);
            crate::lifecycle::apply_found_city(r, ids, &mut w, major, uid, p, String::new());
        }
        assert_eq!(score(w.state(), PlotId::new(106), 4), None);
        assert_eq!(score(w.state(), PlotId::new(107), 4), Some(7));
        assert_eq!(score(w.state(), PlotId::new(108), 7), Some(6));
        w.player_mut(major)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Settler));
        assert_eq!(score(w.state(), PlotId::new(108), 7), None);
        assert_eq!(score(w.state(), PlotId::new(107), 4), Some(7));
    }

    #[test]
    fn occupied_sites_and_invalid_features_are_excluded_even_without_an_observer() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let p = PlotId::new(60);
        for f in [
            Feature::VolcanicSoil,
            Feature::Rainforest,
            Feature::Floodplains,
            Feature::Marsh,
            Feature::Woods,
        ] {
            w.set_feature(p, f);
            assert_eq!(score(w.state(), p, 4), Some(0));
        }
        w.set_feature(p, Feature::Oasis);
        assert_eq!(score(w.state(), p, 4), None);
        w.set_feature(p, Feature::None);
        w.set_resource(p, stock_rules().1.horses);
        assert_eq!(score(w.state(), p, 4), None);
        w.place_village(PlotId::new(61));
        assert_eq!(score(w.state(), PlotId::new(61), 4), None);
        w.set_terrain(PlotId::new(62), Terrain::Mountain, false);
        assert_eq!(score(w.state(), PlotId::new(62), 4), None);
    }

    #[test]
    fn skipped_island_preserves_region_draw_order_and_random_stream() {
        let draw = |full: bool| {
            let (r, ids) = stock_rules();
            let mut s = setup();
            let mut context = crate::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.remove_camp(r, CAMP);
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                240,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ));
            w.update_player_sight(PlayerId::new(1), |p, _, _| p.visible.clear());
            let mut labels = vec![1; 240];
            labels[100..110].fill(if full { 2 } else { 0 });
            labels[110..].fill(if full { 3 } else { 2 });
            w.set_map_regions(
                labels,
                if full {
                    vec![true, false, true]
                } else {
                    vec![true, true]
                },
            );
            let mut map = CampMap::default();
            assert!(map.evaluate(&s) > 0);
            let mut rng = StockRng::from_seed(71);
            let a = map.draw(&mut rng).unwrap();
            let b = map.draw(&mut rng).unwrap();
            assert!(map.draw(&mut rng).is_none());
            assert_eq!(
                (
                    a.index().min(b.index()) < 100,
                    a.index().max(b.index()) >= 110
                ),
                (true, true)
            );
            (a, b, rng.seed(), rng.call_count())
        };
        assert_eq!(draw(false), draw(true));
    }

    #[test]
    fn visibility_is_a_live_veto_and_first_wave_draws_each_region_only_once() {
        let (r, ids) = stock_rules();
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.remove_camp(c6_rules::stock_rules().0, CAMP);
        w.update_player_sight(PlayerId::new(1), |p, _, _| p.visible.clear());
        for _ in 0..5 {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                240,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ));
        }
        w.update_player_sight(BARB, |p, _, _| {
            for i in 0..240 {
                p.visible.insert(i);
            }
        });
        run(&mut s, 1);
        assert!(s.camps().is_empty());
        s.world_mut(&mut context)
            .update_player_sight(BARB, |p, _, _| p.visible.clear());
        run(&mut s, 1);
        assert_eq!(s.camps().len(), 1);
        let first = s.camps()[0].plot;
        assert_eq!(s.tribes()[0].military_turns, 1);
        assert!(s.tribes()[0].defender.is_some());
        run(&mut s, 1);
        assert_eq!(s.camps().len(), 2);
        assert!(s.board().geometry().distance(first, s.camps()[1].plot) > 7);
        s.world_mut(&mut context)
            .remove_camp(c6_rules::stock_rules().0, first);
        run(&mut s, 1);
        assert_eq!(s.camps().len(), 2);
        assert_eq!(s.tribes().len(), 3);
        assert!(!s.tribes()[0].alive);
    }
}

#[cfg(test)]
mod eligibility {
    use super::*;
    use crate::world::barbarians::scenarios::setup;
    use c6_core::{CityId, NaturalWonderKind, WonderKind};
    use crate::state::{WonderSite, climate::Lowland};

    #[test]
    fn flooded_plots_and_even_passable_natural_wonders_cannot_host_camps() {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let p = PlotId::new(60);
        w.set_lowland(p, Lowland::OneMeter);
        w.set_flooded(p, true);
        assert_eq!(score(w.state(), p, 4), None);
        w.set_flooded(p, false);
        assert_eq!(score(w.state(), p, 4), Some(0));
        let kind = c6_rules::natural::SITES
            .iter()
            .position(|(_, site)| !site.impassable)
            .unwrap();
        w.set_natural_wonder(p, NaturalWonderKind::new(kind as u16));
        assert!(w.state().board().is_passable_land(p));
        assert_eq!(score(w.state(), p, 4), None);
        let other = PlotId::new(61);
        let kind = WonderKind::new(0);
        w.place_wonder_site(WonderSite {
            kind,
            city: CityId::NONE,
            plot: other,
            connections: [None; 2],
        });
        assert_eq!(score(w.state(), other, 4), Some(0));
        w.take_wonder_site(other);
        w.complete_wonder(kind, CityId::NONE, other);
        assert_eq!(score(w.state(), other, 4), None);
    }
}
