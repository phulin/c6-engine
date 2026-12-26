//! Ancient starting units and balances. Each player resolves their own
//! handicap before the first unit is initialized.
use super::{CityStateSelection, MapOptions, landscape, spawn_unit};
use crate::{economy::construction, movement, visibility::units::Source};
use c6_core::{BitSet, CityId, EntityId, PlayerId, PlotId, TeamId, UnitId};
use c6_rules::{CityState, CompiledRules, Difficulty, GameSpeed, Leader, StockIds};
use c6_state::{GameState, Player, PlayerKind, WorldMut};

/// A missing handicap inherits the game value, including for human seats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeatDifficulty {
    pub human: bool,
    pub difficulty: Option<Difficulty>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StockSetup<'a> {
    pub leaders: &'a [Leader],
    pub minors: CityStateSelection<'a>,
    pub options: MapOptions,
    pub teams: Option<&'a [TeamId]>,
    pub speed: GameSpeed,
    pub victories: c6_state::VictoryOptions,
    pub difficulty: Difficulty,
    /// Player order, majors then city-states. Missing entries are computer
    /// seats at the game difficulty. City-states are always computer seats.
    pub seats: &'a [SeatDifficulty],
}

pub(super) fn participants(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    setup: StockSetup<'_>,
    majors: u8,
    minors: &[CityState],
    starts: &[PlotId],
) {
    let count = w.state().board().plot_count();
    let mut area_ids = vec![0; count];
    for (id, area) in landscape::areas(w.state().board()).into_iter().enumerate() {
        for plot in area {
            area_ids[plot] = id;
        }
    }
    let majors = usize::from(majors);
    let mut seen = BitSet::new(count);
    for index in 0..majors + minors.len() {
        let (kind, name, minor) = if index < majors {
            (PlayerKind::Major, format!("Player {}", index + 1), None)
        } else {
            let identity = minors[index - majors];
            (
                PlayerKind::CityState,
                identity.name().to_owned(),
                Some(identity),
            )
        };
        let seat = setup.seats.get(index).copied().unwrap_or_default();
        let difficulty = seat.difficulty.unwrap_or(setup.difficulty);
        let human = seat.human && minor.is_none();
        let mut player = Player::new(
            PlayerId::NONE,
            name,
            kind,
            count,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        );
        player.city_state = minor;
        player.gold = i64::from(setup.speed.adjust(10)) * 100;
        player.current_civic = Some(ids.c_code_of_laws);
        player.start_plot = starts.get(index).copied().and_then(PlotId::into_option);
        let (warriors, range) = if minor.is_some() {
            (difficulty.ancient_minor().0, 1)
        } else {
            let (count, grants) = difficulty.ancient_major(human);
            player.founding_grants = grants;
            (count, 2)
        };
        let start = player.start_plot;
        let owner = w.add_player(player);
        if human {
            w.player_mut(owner)
                .unwrap()
                .set_human_difficulty(Some(difficulty));
        } else {
            w.player_mut(owner)
                .unwrap()
                .set_computer_difficulty(Some(difficulty));
        }
        let leader = if minor.is_some() {
            None
        } else {
            r.leader(setup.leaders.get(index).copied())
        };
        if let Some(def) = leader {
            crate::traits::initialize(r, w, owner, def);
        }
        let Some(start) = start else { continue };
        seen.clear();
        // XP2 initializes each Warrior on the start hex before the forced
        // alternate search. A failed search leaves the unit there.
        for i in 0..=warriors {
            let kind = if i == 0 { ids.settler } else { ids.warrior };
            let kind = leader.map_or(kind, |l| l.unit(kind));
            let id = spawn_unit(r, w, owner, kind, start, None);
            if w.state().board().terrain(start).is_water() {
                w.edit_unit(id, |u| u.embarked = true);
            }
            reveal(r, w.state(), id, &mut seen);
            if i != 0 {
                let s = w.state();
                let u = s.units().get(id).unwrap();
                if let Some(to) = movement::placement::search(
                    r,
                    s,
                    u,
                    range,
                    &seen,
                    |p| area_ids[p.index()] == area_ids[start.index()],
                    |p| p == start,
                ) {
                    movement::placement::relocate(r, w, id, to);
                    if i < warriors {
                        reveal(r, w.state(), id, &mut seen);
                    }
                }
            }
            let mp = movement::max_movement(r, w.state(), id);
            w.edit_unit(id, |u| {
                u.movement = mp;
                u.movement_start = mp;
            });
        }
    }
}

// The setup pass needs revealed tiles before SimRuntime publishes visibility.
// Reuse the same unit footprint, including elevation and obscuring features.
fn reveal(r: &CompiledRules, s: &GameState, id: UnitId, seen: &mut BitSet) {
    Source::resolve(r, s, s.units().get(id).unwrap()).visit(r, s.board(), s.districts(), |i, _| {
        seen.insert(i);
    });
}

pub(crate) fn founding(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
) {
    let p = w.state().players().get(owner).unwrap();
    if p.kind == PlayerKind::CityState && p.difficulty().is_some_and(|d| d.ancient_minor().1) {
        // StartingBuildings checks construction at the new district, without
        // the normal production menu's prerequisite technology filter.
        construction::create_building(r, w, city, ids.ancient_walls);
    } else if p.kind == PlayerKind::Major {
        let mut grants = p.founding_grants;
        if grants == Default::default() {
            return;
        }
        // The district hook spends one count per type per newly founded
        // center. Both unsigned unit hashes occupy bucket zero of the
        // two-entry map, so the later Settler row is visited first.
        for (count, kind) in [
            (&mut grants.settlers, ids.settler),
            (&mut grants.builders, ids.builder),
        ] {
            if *count > 0 {
                construction::grant_founding(r, w, city, kind);
                *count -= 1;
            }
        }
        w.player_mut(owner).unwrap().set_founding_grants(grants);
    }
}

#[cfg(test)]
mod tests;
