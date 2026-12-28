//! Input and output adapter for scripts/native/map_replay.py. Only setup
//! metadata enters the simulator. Native plot observations stay in Python.
use c6_core::{EntityId, PlotId};
use c6_rules::{CityState, CityStatePool, Feature, Leader, stock_rules};
use c6_sim::world::{
    CityStateSelection, MapOptions, MatchConfig, Rainfall, ResourceAbundance, SeaLevel,
    StartPosition, Temperature, WorldAge, generate_with_options,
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
    options: [usize; 6],
}

fn main() {
    let input: Setup = serde_json::from_reader(std::io::stdin()).expect("map replay setup");
    let (rules, ids) = stock_rules();
    let mut rules = (**rules).clone();
    let [vikings, maya_gran_colombia, babylon] = input.pool;
    let mut pool = CityStatePool::default();
    if !input.installed {
        pool = CityStatePool {
            vikings,
            maya_gran_colombia,
            babylon,
        };
        // Keep the stable wonder IDs used by Board::landmark. An empty
        // terrain mask precludes all anchors and selection draws.
        for def in &mut rules.rules.natural_wonders {
            if let Some(i) = input
                .wonders
                .iter()
                .position(|&order| order == def.site.order)
            {
                def.site.order = i as u8;
            } else {
                def.site.valid.0 = 0;
            }
        }
        let catalog = &mut rules.rules;
        let position = |d: &c6_rules::resources::Distribution| {
            input
                .resources
                .iter()
                .position(|key| key == &catalog.resources[d.kind.index()].key)
        };
        catalog.distribution.retain(|d| position(d).is_some());
        catalog.distribution.sort_by_key(position);
        assert_eq!(
            catalog.distribution.len(),
            input.resources.len(),
            "unsupported map resources"
        );
    }
    let cfg = MatchConfig {
        seed: input.seed.into(),
        map_seed: input.map_seed.into(),
        city_states: input.city_states,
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
        pool,
        ..Default::default()
    };
    let mut state =
        generate_with_options(&rules, ids, cfg, &input.leaders, minors, options).unwrap();
    // Map generation places the units. Match initialization then publishes sight.
    let mut runtime = c6_sim::runtime::SimRuntime::rebuild(&state);
    c6_sim::visibility::refresh_all(
        &rules,
        &mut state.world_mut(&mut c6_state::DeltaLog::new()),
        &mut runtime,
    );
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
        "wonder_count":rules.natural_wonders.iter().filter(|w| w.site.valid.0!=0).count(),
        "resource_count":rules.distribution.len(),"pool_size":pool.identities().count()})
    );
}
