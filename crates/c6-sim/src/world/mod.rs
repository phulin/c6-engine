//! Deterministic map generation (stock scripts and custom grids)
//! and world objects (rivers, resources, barbarian camps, tribal villages).
//! Map generation uses the map stream. City-state setup uses the sync stream.

pub(crate) mod barbarians;
pub use barbarians::deals::{ClanOffer, clan_offers};
pub use barbarians::interaction::{ClanOptions, clan_options};
pub use barbarians::raids::{at_objective as expedition_at_objective, can_release_raider};
pub use barbarians::rallied as tribe_rallied;
mod coast;
#[cfg(test)]
mod duel;
mod features;
pub(crate) mod geography;
mod hydrology;
mod landscape;
pub use features::Rainfall;
mod natural;
mod opening;
pub use opening::{SeatDifficulty, StockSetup};
pub(crate) use opening::{founding, previous_research, starting_buildings};
mod ranking;
use ranking::rank;
mod regions;
mod resources;
pub use resources::{ResourceAbundance, can_place_resource};
mod roster;
mod setup;
mod starts;
mod terrain;
pub use roster::{CityStatePool, CityStateSelection, CityStateSelectionError};
pub use setup::{MapProfile, MapScript, MapSettings, MapSize};
pub use starts::StartPosition;
pub use terrain::{SeaLevel, Temperature, WorldAge};

/// Generation-time choices independent of the map script and seat count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapOptions {
    pub resources: ResourceAbundance,
    /// Used by all stock terrain scripts, including grid overrides.
    pub starts: StartPosition,
    pub rainfall: Rainfall,
    pub temperature: Temperature,
    pub world_age: WorldAge,
    pub sea_level: SeaLevel,
}

use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Feature, StockIds, Terrain};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind, StandingOrder, Unit};

/// City founding, culture, plot purchases and trait-driven annexation
/// activate improvements only after the new owning city is recorded.
pub(crate) fn activate_annexed_plot(
    rules: &CompiledRules,
    world: &mut c6_state::WorldMut<'_>,
    plot: PlotId,
) {
    crate::movement::borders::annexed(rules, world, plot);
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
    if !camp && !board.has_goody(plot) {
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
        // Placement waits for a clan command. A Coastal Raid instead
        // activates the adjacent shore from the ship's plot.
        if world.state().clan_claim_counter().is_some()
            && unit
                .and_then(|id| world.state().units().get(id))
                .is_some_and(|u| u.plot == plot)
        {
            return false;
        }
        if !barbarians::disperse(rules, world, owner, plot, unit) {
            return false;
        }
        world.report_camp_cleared(owner, plot);
    } else if board.has_meteor(plot) {
        let trigger = unit.and_then(|id| world.state().units().get(id).copied());
        return crate::movement::villages::meteor(rules, world, plot, owner, trigger);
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

impl MatchConfig {
    /// Use the stock calendar limit in place of an explicit turn limit.
    pub fn with_stock_turn_limit(mut self, speed: c6_rules::GameSpeed) -> Self {
        self.turn_limit = speed.turn_limit();
        self
    }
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
    generate_at_speed(
        rules,
        ids,
        cfg,
        leaders,
        minors,
        options,
        Default::default(),
    )
}

pub fn generate_at_speed(
    rules: &CompiledRules,
    ids: StockIds,
    cfg: MatchConfig,
    leaders: &[c6_rules::Leader],
    minors: CityStateSelection<'_>,
    options: MapOptions,
    speed: c6_rules::GameSpeed,
) -> Result<GameState, CityStateSelectionError> {
    generate_seats(
        rules,
        ids,
        cfg,
        StockSetup {
            leaders,
            minors,
            options,
            speed,
            ..Default::default()
        },
    )
}

pub(crate) fn resolve_minors(
    world: &mut c6_state::WorldMut<'_>,
    setup: StockSetup<'_>,
    majors: u8,
    count: u8,
    barbarians: bool,
) -> Result<Vec<c6_rules::CityState>, CityStateSelectionError> {
    let (roster, mut candidates) = setup
        .minors
        .resolve_slots(count as usize, world.gameplay_rng())?;
    if setup.barbarian_clans && barbarians {
        // The last two slots belong to Free Cities and Barbarians.
        candidates.truncate(62usize.saturating_sub(majors as usize + roster.len()));
        world.set_clan_claim_counter(0);
        world.set_clan_seats(
            candidates
                .into_iter()
                .map(|city| (city, setup.difficulty))
                .collect(),
        );
    }
    Ok(roster)
}

pub(crate) fn generate_seats(
    rules: &CompiledRules,
    ids: StockIds,
    cfg: MatchConfig,
    setup: StockSetup<'_>,
) -> Result<GameState, CityStateSelectionError> {
    let StockSetup {
        leaders,
        options,
        speed,
        ..
    } = setup;
    let (width, height, wrap_x) = cfg.profile.dimensions();
    let stock = cfg.profile.stock_selection();
    let board = Board::new(width, height, wrap_x, Terrain::Ocean);
    let mut state = GameState::new_at_era(
        cfg.seed,
        cfg.map_seed,
        cfg.turn_limit,
        board,
        rules.wonders.len(),
        speed,
        setup.start_era,
        setup.custom_turn_limit,
    );
    let mut deltas = DeltaLog::new();
    let mut world = state.world_mut(&mut deltas);
    let roster = resolve_minors(
        &mut world,
        setup,
        cfg.major_players,
        cfg.city_states,
        cfg.barbarians,
    )?;
    // InitializeGameInstance builds both trees before player setup. The
    // first Great Person timeline follows later, at DoBeginTurn.
    crate::progression::research::initialize(rules, &mut world);
    world.initialize_first_impressions(usize::from(cfg.major_players) + roster.len());

    world.edit_climate(|c| {
        c.map_size = stock.map(|(size, _)| size);
    });
    let plot_count = world.state().board().plot_count();
    let w = width as i32;
    let h = height as i32;

    // 1. Generate the selected terrain script or retain the custom grid policy.
    let mut vegetation = Vec::new();
    let (bases, preliminary, original_hills) = if let Some((size, script)) = stock {
        terrain::generate(&mut world, script, options, size)
    } else {
        let mut bases = vec![Terrain::Ocean; plot_count];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) as usize;
                let lat = ((y as f64 / (h - 1).max(1) as f64) - 0.5).abs() * 2.0; // 0 equator..1 poles
                let dx = x - w / 2;
                let dy = y - h / 2;
                let best_dist = ((dx as f64 / (w as f64 * 0.36)).powi(2)
                    + (dy as f64 / (h as f64 * 0.40)).powi(2))
                .sqrt();
                let noise = (world.map_rng().below(100) as f64 - 50.0) / 140.0;
                let score = 1.0 - best_dist + noise;
                let plot = PlotId::from_index(idx);

                if y == 0 || y == h - 1 || score < 0.0 {
                    world.set_terrain(plot, Terrain::Ocean, false);
                } else if score < 0.14 {
                    world.set_terrain(plot, Terrain::Coast, false);
                    bases[idx] = Terrain::Coast;
                } else {
                    world.set_continent(plot, 1);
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
                    if terrain.is_passable_land() {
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

        (
            bases,
            regions::preliminary(world.state().board()),
            c6_core::BitSet::new(0),
        )
    };
    // 2. Trace rivers before growing lakes. Custom grids retain their
    // independent (non-scripted) terrain policy and random draw order.
    if let Some((size, script)) = stock {
        let river_edges = hydrology::generate(&mut world, size, script);
        let rainfall = options.rainfall.level(world.map_rng());
        landscape::floodplains(&mut world, &river_edges);
        coast::ice(&mut world);
        let land = features::vegetation(&mut world, rainfall);
        hydrology::cliffs(&mut world, &original_hills);
        natural::place(rules, &mut world, &bases);
        features::fissures(&mut world, land);
    } else {
        landscape::custom_water(&mut world);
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
            1,
            &biases,
        )
    };
    // Territory names use the participating civilizations' reserved pools.
    // Only the supported Duel rosters have those name associations.
    let configured = leaders.get(..usize::from(cfg.major_players));
    if configured.is_some_and(|seats| {
        seats.iter().all(|leader| {
            rules
                .leader(Some(*leader))
                .is_some_and(|d| d.civilization.has_territory_names())
        })
    }) {
        geography::assign(&mut world, stock);
    }
    populate(rules, ids, &mut world, cfg, setup, &roster, &start_plots);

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

    Ok(state)
}

fn populate(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut c6_state::WorldMut<'_>,
    cfg: MatchConfig,
    setup: StockSetup<'_>,
    roster: &[c6_rules::CityState],
    start_plots: &[PlotId],
) {
    let plot_count = world.state().board().plot_count();
    opening::participants(
        rules,
        ids,
        world,
        setup,
        cfg.major_players,
        roster,
        start_plots,
    );

    // The first camp draw belongs to the first barbarian activation.
    if cfg.barbarians {
        let barbarian = world.add_player(Player::new(
            PlayerId::NONE,
            "Barbarians".into(),
            PlayerKind::Barbarian,
            plot_count,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            c6_core::GovernmentKind::NONE,
        ));
        world
            .player_mut(barbarian)
            .unwrap()
            .set_computer_difficulty(Some(setup.difficulty));
        opening::previous_research(rules, world, barbarian);
    }

    // Resolver::FREE_CITIES takes the last unused seat after NO_BARBARIANS.
    // The hidden computer seat has no starting plot or units.
    if let Some(free) = crate::lifecycle::ownership::free_player(rules, world) {
        world
            .player_mut(free)
            .unwrap()
            .set_computer_difficulty(Some(setup.difficulty));
    }
}

#[cfg(feature = "native-replay")]
pub(crate) fn populate_recording(
    rules: &CompiledRules,
    ids: StockIds,
    state: &mut GameState,
    cfg: MatchConfig,
    setup: StockSetup<'_>,
    starts: &[PlotId],
) -> Result<(), CityStateSelectionError> {
    let mut deltas = DeltaLog::new();
    let mut world = state.world_mut(&mut deltas);
    let roster = resolve_minors(
        &mut world,
        setup,
        cfg.major_players,
        cfg.city_states,
        cfg.barbarians,
    )?;
    assert_eq!(starts.len(), cfg.major_players as usize + roster.len());
    crate::progression::research::initialize(rules, &mut world);
    world.initialize_first_impressions(starts.len());
    world.edit_climate(|c| c.map_size = cfg.profile.stock_selection().map(|(size, _)| size));
    world.recompute_fresh_water();
    coast::mark_lowlands(&mut world);
    populate(rules, ids, &mut world, cfg, setup, &roster, starts);
    Ok(())
}

pub(crate) fn spawn_unit(
    rules: &CompiledRules,
    world: &mut c6_state::WorldMut<'_>,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    plot: PlotId,
    tribe: Option<c6_core::TribeId>,
) -> UnitId {
    world.spawn_placed(
        rules,
        fresh_unit(rules, world.state(), owner, kind, plot, tribe),
    )
}

/// Construct the default instance before choosing its final placement.
pub(crate) fn fresh_unit(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    plot: PlotId,
    tribe: Option<c6_core::TribeId>,
) -> Unit {
    let def = rules.unit(kind);
    let mp = crate::movement::initial_movement(rules, state, owner, def);
    Unit {
        tribe,
        id: UnitId::NONE,
        owner,
        kind,
        plot,
        hp: Unit::MAX_HP,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: crate::combat::BASE_ATTACKS,
        // PlayerUnits effects fire at creation, before a captured civilian
        // restores its remaining charges. No city participated in this grant.
        charges: if def.flags.can_improve {
            def.charges.saturating_add(
                crate::modifiers::sum_i32(
                    rules,
                    state,
                    c6_rules::TargetKind::Player,
                    c6_rules::Channel::BuilderCharges,
                    &crate::modifiers::EvalContext::for_player(owner),
                )
                .max(0) as u8,
            )
        } else {
            def.charges
        },
        xp: 0,
        level: 0,
        promotions: Default::default(),
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        standing_order: StandingOrder::None,
        avoid_capture: false,
        acted_this_turn: false,
        eligible_to_heal: false,
        religion: None,
    }
}
