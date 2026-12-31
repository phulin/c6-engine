//! Deterministic map generation (stock scripts and custom grids)
//! and world objects (rivers, resources, barbarian camps, tribal villages).
//! Map generation uses the map stream. City-state setup uses the sync stream.

pub(crate) mod barbarians;
pub use barbarians::deals::{ClanOffer, clan_offers};
pub use barbarians::interaction::{ClanOptions, clan_options};
pub use barbarians::ocean_coast;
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
pub(crate) use opening::{founding, starting_buildings};
mod ranking;
use ranking::rank;
mod regions;
mod resources;
pub use resources::{ResourceAbundance, can_place_resource};
mod roster;
mod setup;
mod starts;
mod terrain;
pub use roster::{CityStateSelection, CityStateSelectionError};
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

use crate::state::{Board, GameState, Player, PlayerKind, StandingOrder, Unit};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{Feature, Terrain};

/// City founding, culture, plot purchases and trait-driven annexation
/// activate improvements only after the new owning city is recorded.
pub(crate) fn activate_annexed_plot(world: &mut crate::WorldMut<'_>, plot: PlotId) {
    crate::movement::borders::annexed(world, plot);
    crate::combat::air::annexed(world, plot);
    activate_site(world, plot, None);
}

/// Placement from a grant, forced relocation or raid has no movement report.
/// Include rewards in the command report at action settlement.
pub(crate) fn activate_site(
    world: &mut crate::WorldMut<'_>,
    plot: PlotId,
    unit: Option<UnitId>,
) -> bool {
    let board = world.state().board();
    let camp = board.has_camp(plot);
    if !camp && !board.has_goody(plot) {
        return false;
    }
    let owner = if let Some(id) = unit {
        let Some(u) = crate::movement::activating_unit(world.state(), id) else {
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
        if !barbarians::disperse(world, owner, plot, unit) {
            return false;
        }
    } else if board.has_meteor(plot) {
        let trigger = unit.and_then(|id| world.state().units().get(id).copied());
        return crate::movement::villages::meteor(world, plot, owner, trigger);
    } else {
        let claimed = match unit {
            None => crate::movement::villages::annex(world, plot, owner),
            Some(id) => crate::movement::villages::enter(world, plot, id),
        };
        if !claimed {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug)]
pub struct MatchConfig {
    pub content: c6_rules::Content,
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
            content: c6_rules::Content::INSTALLED,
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

pub(crate) fn resolve_minors(
    world: &mut crate::WorldMut<'_>,
    setup: StockSetup<'_>,
    majors: u8,
    count: u8,
    barbarians: bool,
) -> Result<Vec<c6_rules::CityState>, CityStateSelectionError> {
    let mut rng = world.state().rng().gameplay;
    let slots = setup
        .minors
        .resolve_slots(world.rules().content, count as usize, &mut rng);
    world.set_gameplay_rng(rng);
    let (roster, mut candidates) = slots?;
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

pub fn generate(
    cfg: MatchConfig,
    setup: StockSetup<'_>,
) -> Result<GameState, crate::TeamMatchError> {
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
        cfg.content,
        speed,
        setup.start_era,
        setup.custom_turn_limit,
    );
    let rules = state.rules();
    let mut context = crate::SimRuntime::setup();
    let mut world = state.world_mut(&mut context);
    let roster = resolve_minors(
        &mut world,
        setup,
        cfg.major_players,
        cfg.city_states,
        cfg.barbarians,
    )
    .map_err(crate::TeamMatchError::CityStates)?;
    // InitializeGameInstance builds both trees before player setup. The
    // first Great Person timeline follows later, at DoBeginTurn.
    crate::progression::research::initialize(&mut world);
    world.initialize_first_impressions(usize::from(cfg.major_players) + roster.len());

    world.set_climate_map_size(stock.map(|(size, _)| size));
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
                let noise = (world.draw_map(100) as f64 - 50.0) / 140.0;
                let score = 1.0 - best_dist + noise;
                let plot = PlotId::from_index(idx);

                if y == 0 || y == h - 1 || score < 0.0 {
                    world.set_terrain(plot, Terrain::Ocean, false);
                } else if score < 0.14 {
                    world.set_terrain(plot, Terrain::Coast, false);
                    bases[idx] = Terrain::Coast;
                } else {
                    world.set_continent(plot, 1);
                    let roll = world.draw_map(100);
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
                        let froll = world.draw_map(100);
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
        let rainfall = options.rainfall.level(&mut world);
        landscape::floodplains(&mut world, &river_edges);
        coast::ice(&mut world);
        let land = features::vegetation(&mut world, rainfall);
        hydrology::cliffs(&mut world, &original_hills);
        natural::place(&mut world, &bases);
        features::fissures(&mut world, land);
    } else {
        landscape::custom_water(&mut world);
        landscape::features(&mut world, vegetation, &bases);
    }
    regions::assign(&mut world, preliminary);
    world.recompute_fresh_water();

    coast::mark_lowlands(&mut world);

    // 3. Resources are allocated by continent, latitude and availability.
    resources::place(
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
        world.shuffle_map(&mut candidates);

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
    populate(&mut world, cfg, setup, &roster, &start_plots);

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

    configure_seats(&mut world, setup)?;
    Ok(state)
}

fn configure_seats(
    world: &mut crate::WorldMut<'_>,
    setup: StockSetup<'_>,
) -> Result<(), crate::TeamMatchError> {
    if let Some(teams) = setup.teams {
        world
            .initialize_teams(teams)
            .map_err(crate::TeamMatchError::Teams)?;
    }
    world.set_victory_options(setup.victories);
    Ok(())
}

fn populate(
    world: &mut crate::WorldMut<'_>,
    cfg: MatchConfig,
    setup: StockSetup<'_>,
    roster: &[c6_rules::CityState],
    start_plots: &[PlotId],
) {
    let rules = world.rules();
    let plot_count = world.state().board().plot_count();
    opening::participants(world, setup, cfg.major_players, roster, start_plots);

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
        world.set_computer_difficulty(barbarian, Some(setup.difficulty));
        opening::previous_research(world, barbarian);
    }

    // Resolver::FREE_CITIES takes the last unused seat after NO_BARBARIANS.
    // The hidden computer seat has no starting plot or units.
    if world.state().players().slot_count() < 64 {
        let free = world.add_player(Player::new(
            PlayerId::NONE,
            "Free Cities".into(),
            PlayerKind::FreeCities,
            plot_count,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            c6_core::GovernmentKind::NONE,
        ));
        opening::previous_research(world, free);
        crate::visibility::survey_world(world, free);
        // InitializeAISystems establishes surprise wars only against majors.
        // SetAtWar also introduces the pair even without a visible unit.
        for i in 0..world.state().players().slot_count() {
            let other = PlayerId::new(i as u32);
            if world
                .state()
                .players()
                .get(other)
                .is_some_and(|p| p.kind == PlayerKind::Major)
            {
                world.set_met(free, other);
                world.begin_war(free, other, crate::state::diplomacy::WarCause::Surprise);
            }
        }

        world.set_computer_difficulty(free, Some(setup.difficulty));
    }
}

pub(crate) fn populate_map(
    world: &mut crate::WorldMut<'_>,
    cfg: MatchConfig,
    setup: StockSetup<'_>,
    starts: &[PlotId],
) -> Result<(), crate::TeamMatchError> {
    let roster = resolve_minors(
        world,
        setup,
        cfg.major_players,
        cfg.city_states,
        cfg.barbarians,
    )
    .map_err(crate::TeamMatchError::CityStates)?;
    assert_eq!(starts.len(), cfg.major_players as usize + roster.len());
    crate::progression::research::initialize(world);
    world.initialize_first_impressions(starts.len());
    world.set_climate_map_size(cfg.profile.stock_selection().map(|(size, _)| size));
    world.recompute_fresh_water();
    coast::mark_lowlands(world);
    populate(world, cfg, setup, &roster, starts);
    configure_seats(world, setup)
}

pub(crate) fn spawn_unit(
    world: &mut crate::WorldMut<'_>,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    plot: PlotId,
    tribe: Option<c6_core::TribeId>,
) -> UnitId {
    world.spawn_unit(fresh_unit(world.state(), owner, kind, plot, tribe))
}

/// Construct the default instance before choosing its final placement.
pub fn fresh_unit(
    state: &GameState,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    plot: PlotId,
    tribe: Option<c6_core::TribeId>,
) -> Unit {
    let rules = state.rules();
    let def = rules.unit(kind);
    let mp = crate::movement::initial_movement(state, owner, def);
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
                crate::modifiers::Evaluation::for_player(state, owner)
                    .sum_i32(
                        c6_rules::TargetKind::Player,
                        c6_rules::Channel::BuilderCharges,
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
