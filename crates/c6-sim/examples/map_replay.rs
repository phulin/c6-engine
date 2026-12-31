//! Input and output adapter for scripts/native/map_replay.py. Only setup
//! metadata enters the simulator. Native plot observations stay in Python.
use c6_core::{EntityId, PlotId};
use c6_rules::{CityState, Content, Feature, Leader};
use c6_sim::world::{
    CityStateSelection, MapOptions, MatchConfig, Rainfall, ResourceAbundance, SeaLevel,
    StartPosition, Temperature, WorldAge, generate,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Setup {
    seed: u32,
    map_seed: u32,
    leaders: [Leader; 2],
    city_states: u8,
    seats: Vec<Option<CityState>>,
    pool: [bool; 3],
    wonders: Vec<u8>,
    resources: Vec<String>,
    installed: bool,
    teddy_personas: bool,
    options: [usize; 6],
}

fn main() {
    let input: Setup = serde_json::from_reader(std::io::stdin()).expect("map replay setup");
    let [vikings, maya_gran_colombia, babylon] = input.pool;
    let content = if input.installed {
        Content::INSTALLED
    } else {
        Content {
            teddy_personas: input.teddy_personas,
            vikings,
            maya_gran_colombia,
            babylon,
            khmer_indonesia: input.wonders.contains(&12),
            australia: input.wonders.contains(&16),
            rise_and_fall: input.wonders.contains(&17),
            ..Content::NO_EXTRA_PACKS
        }
    };
    let rules = content.compiled();
    let mut wonders: Vec<_> = c6_core::NaturalWonderKind::ALL
        .iter()
        .copied()
        .filter(|&kind| content.natural_wonder_enabled(kind))
        .map(|kind| rules.natural_wonders[kind.index()].site.order)
        .collect();
    wonders.sort_unstable();
    if !input.installed {
        assert_eq!(input.wonders, wonders, "unsupported map wonder order");
        assert!(
            rules
                .distribution
                .iter()
                .map(|d| &rules.resource(d.kind).key)
                .eq(&input.resources),
            "unsupported map resource order"
        );
    }
    let cfg = MatchConfig {
        game: c6_sim::GameSettings {
            content,
            seed: input.seed.into(),
            map_seed: input.map_seed.into(),
            ..Default::default()
        },
        roster: c6_sim::Roster {
            city_states: input.city_states,
            ..Default::default()
        },
        ..Default::default()
    };
    let [a, t, r, s, d, p] = input.options.map(|i| i - 1);
    let options = MapOptions {
        world_age: [
            WorldAge::New,
            WorldAge::Standard,
            WorldAge::Old,
            WorldAge::Random,
        ][a],
        temperature: [
            Temperature::Hot,
            Temperature::Temperate,
            Temperature::Cold,
            Temperature::Random,
        ][t],
        rainfall: [
            Rainfall::Arid,
            Rainfall::Standard,
            Rainfall::Wet,
            Rainfall::Random,
        ][r],
        sea_level: [
            SeaLevel::Low,
            SeaLevel::Standard,
            SeaLevel::High,
            SeaLevel::Random,
        ][s],
        resources: [
            ResourceAbundance::Sparse,
            ResourceAbundance::Standard,
            ResourceAbundance::Abundant,
            ResourceAbundance::Random,
        ][d],
        starts: [
            StartPosition::Balanced,
            StartPosition::Standard,
            StartPosition::Legendary,
        ][p],
    };
    let minors = CityStateSelection {
        seats: &input.seats,
        ..Default::default()
    };
    let mut state = generate(c6_sim::MatchConfig {
        options,
        roster: c6_sim::Roster {
            leaders: &input.leaders,
            minors,
            ..cfg.roster
        },
        ..cfg
    })
    .unwrap();
    // Compute starting sight after placing the units.
    c6_sim::visibility::refresh_all(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()));
    let b = state.board();
    let plots: Vec<_> = (0..b.plot_count())
        .map(|i| {
            let p = PlotId::from_index(i);
            let (river, cliff) = b.edge_masks(p);
            let terrain = format!(
                "{:?}{}",
                b.terrain(p),
                if b.is_hills(p) { "_HILLS" } else { "" }
            );
            let feature = match b.natural_wonder(p) {
                Some(id) => json!(c6_rules::natural::SITES[id.index()].1.order),
                None => match b.feature(p) {
                    Feature::None | Feature::Lake => json!(null),
                    f => json!(f),
                },
            };
            json!([
                terrain.to_uppercase(),
                feature,
                b.resource(p).map(|id| &rules.resource(id).key),
                river,
                cliff,
                b.has_village(p)
            ])
        })
        .collect();
    let starts: Vec<_> = state
        .players()
        .iter()
        .filter_map(|(_, p)| p.start_plot.map(|s| s.index()))
        .collect();
    let cities: Vec<_> = state
        .players()
        .iter()
        .filter_map(|(_, p)| p.city_state)
        .collect();
    let players: Vec<_> = state
        .players()
        .iter()
        .map(|(_, p)| {
            let units: Vec<_> = p
                .units
                .iter()
                .map(|&id| {
                    let u = state.units().get(id).unwrap();
                    json!([
                        rules.unit(u.kind).key,
                        u.plot.index(),
                        u.hp,
                        u.fortified_turns,
                        u.movement.q8(),
                        u.attacks_remaining,
                        u.charges
                    ])
                })
                .collect();
            json!({"units":units, "visible":p.visible.iter_ones().collect::<Vec<_>>(),
               "discovered":p.discovered.iter_ones().collect::<Vec<_>>()})
        })
        .collect();
    println!(
        "{}",
        json!({"players":players,"plots":plots,"starts":starts,"city_states":cities,
        "wonder_count":wonders.len(),
        "resource_count":rules.distribution.len(),"pool_size":content.city_states().count()})
    );
}
