//! Deterministic map generation (Duel Pangaea, Standard Continents, custom)
//! and world objects (rivers, resources, barbarian camps, tribal villages).
//! Map generation uses the map stream. City-state setup uses the sync stream.

pub(crate) mod barbarians;
pub use barbarians::raids::at_objective as expedition_at_objective;
pub use barbarians::rallied as tribe_rallied;
mod coast;
mod features;
mod landscape;
pub use features::Rainfall;
mod natural;
mod ranking;
use ranking::rank;
mod regions;
mod resources;
pub use resources::{ResourceAbundance, can_place_resource};
mod roster;
mod setup;
mod starts;
pub use roster::{CityStatePool, CityStateSelection, CityStateSelectionError};
pub use setup::{MapProfile, MapScript, MapSettings, MapSize};
pub use starts::StartPosition;

/// Generation-time choices independent of the map script and seat count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapOptions {
    pub resources: ResourceAbundance,
    /// Used by the Pangaea and Continents scripts, including grid overrides.
    pub starts: StartPosition,
    pub rainfall: Rainfall,
}

use c6_core::{Direction, EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Feature, StockIds, Terrain};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind, StandingOrder, Unit};

/// City founding, culture, plot purchases and trait-driven annexation
/// activate improvements only after the new owning city is recorded.
pub(crate) fn activate_annexed_plot(
    rules: &CompiledRules,
    world: &mut c6_state::WorldMut<'_>,
    plot: PlotId,
) {
    crate::combat::air::annexed(rules, world, plot);
    activate_site(rules, world, plot, None);
}

/// Placement from a grant, forced relocation or raid has no movement report.
/// Carry its rewards on the delta log for publication at action settlement.
pub(crate) fn activate_site(
    rules: &CompiledRules,
    world: &mut c6_state::WorldMut<'_>,
    plot: PlotId,
    unit: Option<UnitId>,
) -> bool {
    let board = world.state().board();
    let camp = board.has_camp(plot);
    if !camp && !board.has_village(plot) {
        return false;
    }
    let owner = if let Some(id) = unit {
        let Some(u) = crate::movement::activating_unit(rules, world.state(), id) else {
            return false;
        };
        u.owner
    } else if let Some(owner) = board.owner(plot) {
        owner
    } else {
        return false;
    };
    if camp {
        if !barbarians::disperse(rules, world, owner, plot, unit) {
            return false;
        }
        world.report_camp_cleared(owner, plot);
    } else {
        let claimed = match unit {
            None => crate::movement::villages::annex(rules, world, plot, owner),
            Some(id) => crate::movement::villages::enter(rules, world, plot, id),
        };
        if !claimed {
            return false;
        }
        world.report_village_claimed(owner, plot);
    }
    true
}

#[derive(Clone, Copy, Debug)]
pub struct MatchConfig {
    pub seed: u64,
    pub map_seed: u64,
    pub profile: MapProfile,
    pub major_players: u8,
    pub city_states: u8,
    pub barbarians: bool,
    pub tribal_villages: bool,
    pub turn_limit: u32,
}

impl Default for MatchConfig {
    fn default() -> Self {
        Self {
            seed: 1,
            map_seed: 1,
            profile: MapProfile::DuelPangaea,
            major_players: 2,
            city_states: 2,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 500,
        }
    }
}

pub fn generate_game(rules: &CompiledRules, ids: StockIds, cfg: MatchConfig) -> GameState {
    generate_with_leaders(rules, ids, cfg, &[])
}

pub fn generate_with_leaders(
    rules: &CompiledRules,
    ids: StockIds,
    cfg: MatchConfig,
    leaders: &[c6_rules::Leader],
) -> GameState {
    generate_with_roster(rules, ids, cfg, leaders, CityStateSelection::default())
        .expect("default city-state selection")
}

pub fn generate_with_roster(
    rules: &CompiledRules,
    ids: StockIds,
    cfg: MatchConfig,
    leaders: &[c6_rules::Leader],
    minors: CityStateSelection<'_>,
) -> Result<GameState, CityStateSelectionError> {
    generate_with_options(rules, ids, cfg, leaders, minors, MapOptions::default())
}

pub fn generate_with_options(
    rules: &CompiledRules,
    ids: StockIds,
    cfg: MatchConfig,
    leaders: &[c6_rules::Leader],
    minors: CityStateSelection<'_>,
    options: MapOptions,
) -> Result<GameState, CityStateSelectionError> {
    let (width, height, wrap_x) = cfg.profile.dimensions();
    let stock = cfg.profile.stock_selection();
    // Current elevation fields have one or two centers, independent
    // of the number of named continents in the map settings.
    let continents = if matches!(stock, Some((_, MapScript::Continents))) {
        2u8
    } else {
        1u8
    };
    let board = Board::new(width, height, wrap_x, Terrain::Ocean);
    let mut state = GameState::new(
        cfg.seed,
        cfg.map_seed,
        cfg.turn_limit,
        board,
        rules.wonders.len(),
    );
    let mut deltas = DeltaLog::new();
    let mut world = state.world_mut(&mut deltas);
    let roster = minors.resolve(cfg.city_states as usize, world.gameplay_rng())?;

    world.edit_climate(|c| {
        c.map_size = stock.map(|(size, _)| size);
    });
    let plot_count = world.state().board().plot_count();
    let w = width as i32;
    let h = height as i32;

    // 1. Sculpt land elevation & terrain bands (latitude-based climate + continent blobs).
    let mut vegetation = Vec::new();
    let mut bases = vec![Terrain::Ocean; plot_count];
    let centers: Vec<(i32, i32)> = if continents == 1 {
        vec![(w / 2, h / 2)]
    } else {
        vec![(w / 4, h / 2), (3 * w / 4, h / 2)]
    };

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            let lat = ((y as f64 / (h - 1).max(1) as f64) - 0.5).abs() * 2.0; // 0 equator..1 poles
            let mut best_dist = 999.0f64;
            let mut best_cont = 1u8;
            for (ci, &(cx, cy)) in centers.iter().enumerate() {
                let mut dx = (x - cx).abs();
                if wrap_x {
                    dx = dx.min(w - dx);
                }
                let dy = y - cy;
                let rx = if continents == 1 {
                    (w as f64) * 0.36
                } else {
                    (w as f64) * 0.21
                };
                let ry = (h as f64) * 0.40;
                let d = ((dx as f64 / rx).powi(2) + (dy as f64 / ry).powi(2)).sqrt();
                if d < best_dist {
                    best_dist = d;
                    best_cont = (ci + 1) as u8;
                }
            }
            let noise = (world.map_rng().below(100) as f64 - 50.0) / 140.0;
            let score = 1.0 - best_dist + noise;
            let plot = PlotId::from_index(idx);

            if y == 0 || y == h - 1 || score < 0.0 {
                world.set_terrain(plot, Terrain::Ocean, false);
            } else if score < 0.14 {
                world.set_terrain(plot, Terrain::Coast, false);
                bases[idx] = Terrain::Coast;
            } else {
                world.set_continent(plot, best_cont);
                let roll = world.map_rng().below(100);
                let is_mountain = score > 0.78 && roll < 22;
                let is_hills = !is_mountain && roll < 28;
                let base = if lat > 0.85 {
                    Terrain::Snow
                } else if lat > 0.68 {
                    Terrain::Tundra
                } else if lat < 0.22 && roll % 5 == 0 {
                    Terrain::Desert
                } else if roll % 2 == 0 {
                    Terrain::Grassland
                } else {
                    Terrain::Plains
                };
                bases[idx] = base;
                let terrain = if is_mountain { Terrain::Mountain } else { base };
                world.set_terrain(plot, terrain, is_hills);
                // Unlisted custom maps retain their original sampling policy.
                if stock.is_none() && terrain.is_passable_land() {
                    let froll = world.map_rng().below(100);
                    let feat = match terrain {
                        Terrain::Grassland | Terrain::Plains => {
                            if lat < 0.35 && froll < 18 {
                                Feature::Rainforest
                            } else if froll < 36 {
                                Feature::Woods
                            } else if terrain == Terrain::Grassland && !is_hills && froll < 42 {
                                Feature::Marsh
                            } else {
                                Feature::None
                            }
                        }
                        Terrain::Tundra if froll < 25 => Feature::Woods,
                        Terrain::Desert if !is_hills && froll < 5 => Feature::Oasis,
                        _ => Feature::None,
                    };
                    if feat != Feature::None {
                        vegetation.push((plot, feat));
                    }
                }
            }
        }
    }

    // Upgrade ocean plots adjacent to land into Coast.
    let to_coast: Vec<PlotId> = (0..plot_count)
        .map(PlotId::from_index)
        .filter(|&p| {
            world.state().board().terrain(p) == Terrain::Ocean
                && world
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|n| !world.state().board().terrain(n).is_water())
        })
        .collect();
    for p in to_coast {
        world.set_terrain(p, Terrain::Coast, false);
    }

    // Settlement warnings use the same regions even if camps are disabled.
    let preliminary = regions::preliminary(world.state().board());
    landscape::lakes(&mut world);

    // 2. Trace short river segments from distinct land sources.
    let mut sources: Vec<_> = (0..plot_count)
        .map(PlotId::from_index)
        .filter(|&p| world.state().board().is_passable_land(p))
        .collect();
    world.map_rng().shuffle(&mut sources);
    let river_count = ((width as usize * height as usize) / 220).clamp(3, 18);
    let mut river_edges = Vec::with_capacity(river_count * 16);
    for (river, mut cur) in sources.into_iter().take(river_count).enumerate() {
        for _ in 0..8 {
            let dir = Direction::ALL[world.map_rng().below(6) as usize];
            if let Some(next) = world.state().board().geometry().neighbor(cur, dir) {
                if world.state().board().terrain(next).is_water() {
                    break;
                }
                let new_edge = !world.state().board().has_river_edge(cur, dir);
                world.set_river(cur, dir);
                if new_edge {
                    river_edges.push((cur, river as u32, dir.bit()));
                    river_edges.push((next, river as u32, dir.opposite().bit()));
                }
                cur = next;
            }
        }
    }
    if stock.is_some() {
        landscape::volcanoes(&mut world);
        let rainfall = options.rainfall.level(world.map_rng());
        landscape::floodplains(&mut world, &river_edges);
        coast::ice(&mut world);
        let land = features::vegetation(&mut world, rainfall);
        natural::place(rules, &mut world, &bases);
        features::fissures(&mut world, land);
    } else {
        landscape::floodplains(&mut world, &river_edges);
        landscape::features(rules, &mut world, vegetation, &bases);
    }
    regions::assign(&mut world, preliminary);
    world.recompute_fresh_water();

    coast::mark_lowlands(&mut world);

    // 3. Resources are allocated by continent, latitude and availability.
    resources::place(
        rules,
        &mut world,
        stock,
        options.resources,
        if stock.is_some() {
            options.starts
        } else {
            StartPosition::Standard
        },
    );

    // 4. Create Players: Major Civs, City-States, and Barbarian player.
    let mut candidates = Vec::new();
    let start_plots = if let Some(stock) = stock {
        starts::place(
            rules,
            ids,
            &mut world,
            stock,
            cfg.major_players.into(),
            leaders,
            &roster,
            &bases,
            options.starts,
        )
    } else {
        // Explicit, unlisted custom boards keep their original placement policy.
        let total_settled = cfg.major_players as usize + roster.len();

        // Pick well-spaced fertile land start positions.
        candidates = (0..plot_count)
            .map(PlotId::from_index)
            .filter(|&p| {
                let t = world.state().board().terrain(p);
                world.state().board().natural_wonder(p).is_none()
                    && matches!(t, Terrain::Grassland | Terrain::Plains)
            })
            .collect();
        world.map_rng().shuffle(&mut candidates);

        let biases: Vec<_> = leaders
            .iter()
            .take(cfg.major_players as usize)
            .map(|&l| {
                rules
                    .leader(Some(l))
                    .map_or(c6_rules::StartBias::None, |d| d.bias)
            })
            .collect();
        landscape::starts(
            world.state().board(),
            &candidates,
            cfg.major_players as usize,
            total_settled,
            continents,
            &biases,
        )
    };
    // Major players start with 1 Settler + 1 Warrior on their start plot.
    for i in 0..cfg.major_players as usize {
        let pid = world.add_player(Player::new(
            PlayerId::NONE,
            format!("Player {}", i + 1),
            PlayerKind::Major,
            plot_count,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
        if let Some(def) = rules.leader(leaders.get(i).copied()) {
            crate::traits::initialize(rules, &mut world, pid, def);
        }
        if let Some(start) = start_plots.get(i).copied().and_then(PlotId::into_option) {
            world.player_mut(pid).unwrap().set_start_plot(Some(start));
            let warrior = rules
                .leader(leaders.get(i).copied())
                .map_or(ids.warrior, |d| d.unit(ids.warrior));
            for kind in [ids.settler, warrior] {
                let id = spawn_unit(rules, &mut world, pid, kind, start, None);
                if world.state().board().terrain(start).is_water() {
                    world.edit_unit(id, |u| u.embarked = true);
                    let mp = crate::movement::max_movement(rules, world.state(), id);
                    world.edit_unit(id, |u| {
                        u.movement = mp;
                        u.movement_start = mp;
                    });
                }
            }
        }
    }

    // City-States start with 1 Settler + 1 Warrior.
    for (i, identity) in roster.into_iter().enumerate() {
        let mut minor = Player::new(
            PlayerId::NONE,
            identity.name().to_owned(),
            PlayerKind::CityState,
            plot_count,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        );
        minor.city_state = Some(identity);
        let pid = world.add_player(minor);
        if let Some(start) = start_plots
            .get(cfg.major_players as usize + i)
            .copied()
            .and_then(PlotId::into_option)
        {
            world.player_mut(pid).unwrap().set_start_plot(Some(start));
            spawn_unit(rules, &mut world, pid, ids.settler, start, None);
            spawn_unit(rules, &mut world, pid, ids.warrior, start, None);
        }
    }

    // The first camp draw belongs to the first barbarian activation.
    if cfg.barbarians {
        world.add_player(Player::new(
            PlayerId::NONE,
            "Barbarians".into(),
            PlayerKind::Barbarian,
            plot_count,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
    }

    // Tribal Villages.
    if cfg.tribal_villages && stock.is_some() {
        starts::villages(&mut world, &start_plots);
    } else if cfg.tribal_villages {
        let village_target = (plot_count / 120).clamp(3, 24);
        let mut placed = 0;
        for &cand in &candidates {
            if placed >= village_target {
                break;
            }
            if start_plots
                .iter()
                .all(|&s| world.state().board().geometry().distance(s, cand) >= 4)
            {
                world.place_village(cand);
                placed += 1;
            }
        }
    }

    crate::progression::research::initialize(rules, &mut world);
    Ok(state)
}

pub(crate) fn spawn_unit(
    rules: &CompiledRules,
    world: &mut c6_state::WorldMut<'_>,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    plot: PlotId,
    tribe: Option<c6_core::TribeId>,
) -> UnitId {
    let def = rules.unit(kind);
    let mp = MovementPoints::from_whole(def.base_movement as u32);
    world.spawn_unit(Unit {
        tribe,
        id: UnitId::NONE,
        owner,
        kind,
        plot,
        hp: Unit::MAX_HP,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        attacks_remaining: if def.is_combat() { 1 } else { 0 },
        charges: def.charges,
        xp: 0,
        level: 0,
        promotions: Default::default(),
        promotion_choices: None,
        formation: Default::default(),
        exit_cost: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        standing_order: StandingOrder::None,
        acted_this_turn: false,
        religion: None,
    })
}
