use super::{opening, seat};
use c6_core::{
    CityId, DistrictId, EntityId, MovementPoints, PlayerId, PlotId, ResourceKind, RouteTier,
    StockRng, UnitId,
};
use c6_rules::{Age, Era, Feature};
use c6_sim::{
    SimRuntime, WorldMut,
    state::{City, District, GameState, income::TICK},
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

#[derive(Deserialize)]
pub struct Frame {
    pub(super) event_index: u64,
    pub(super) step: u32,
    pub(super) file: String,
    pub(super) terminal: bool,
    pub(super) turn: u32,
    pub(super) random: [u32; 2],
    pub(super) units: Vec<Sample>,
    pub(super) cities: Vec<(u32, u32, u32, u16, u32, u32, bool, bool)>,
    pub(super) production: Option<Vec<(u32, u32, String, i32)>>,
    pub(super) focus: Vec<(u32, u32, u8, u8)>,
    ages: (String, u32, [i8; 6]),
    buildings: Vec<(u32, u32, String, u32, bool, usize)>,
    pub(super) governors: [super::governors::Roster; 6],
    pub(super) governments: [super::government::Cabinet; 6],
    contacts: Vec<(u32, u32, bool, bool)>,
    named_rivers: Vec<u32>,
    named_places: Vec<(u32, u16, u32)>,
    roads: Vec<(u32, usize, bool)>,
    sight: Vec<(Vec<usize>, Vec<usize>)>,
    land: Vec<(u32, u32, u32)>,
    wonders: HashMap<u32, String>,
    districts: Vec<(u32, u32, String, bool)>,
    tiles: Vec<(String, String, Option<String>, Option<String>, bool)>,
    pub(super) tech: Vec<Account>,
    pub(super) civic: Vec<Account>,
    unknown: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Account {
    values: Vec<(String, bool, bool, i64)>,
    pub(super) queue: Option<Vec<String>>,
    overflow: Option<i64>,
}

impl Account {
    pub(super) fn resolve_queue<K>(&self, resolve: impl Fn(&str) -> Option<K>) -> Option<Vec<K>> {
        self.queue
            .as_ref()?
            .iter()
            .map(|name| resolve(name))
            .collect()
    }
}

#[derive(Deserialize, rkyv::Archive, rkyv::Serialize)]
#[archive(check_bytes)]
pub(super) struct Sample {
    pub(super) owner: u32,
    pub(super) id: u32,
    #[serde(default)]
    pub(super) unit_key: String,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) experience: Option<(u16, u8, u8, i32, i32, Vec<String>)>,
    rank: Option<i8>,
    builds: Option<u8>,
    activity: String,
    pub(super) moves: u32,
    pub(super) damage: i16,
    pub(super) attacks: u8,
    pub(super) embarked: u8,
    pub(super) fortify: u8,
}

// The closed list of imported fields above is intentional. Storage required by
// GameState outside it is scratch and must never be compared or used to certify
// a dependent command. An absent account is distinct from a zero balance.
pub const UNRESOLVED: &[&str] = &[
    "phase, controller cursor and pending choices",
    "player survival, personal era, heroic status, economy, restored policy effects, governor title sources, religion, research grants, treaties and open borders",
    "historical plot memory, shared sight sources, espionage and gossip",
    "city production, loyalty, workers, damage and founding history",
    "district health, costs, progress and trade routes",
    "unit orders, promotions, escorts, non-builder charges, fuel, experience, religion and movement modifiers",
    "climate, tribal history, great people, congress and victory",
];

pub struct Snapshot {
    pub(super) state: GameState,
    pub(super) cities: HashMap<(PlayerId, u32), CityId>,
    pub(super) units: HashMap<(PlayerId, u32), UnitId>,
    pub unknown: BTreeSet<String>,
}

pub struct Template {
    base: GameState,
    owners: Vec<u32>,
}

pub(super) fn coordinate(x: u32, y: u32) -> Result<PlotId, String> {
    if x < 74 && y < 46 {
        Ok(PlotId::new(y * 74 + x))
    } else {
        Err(format!("invalid plot {x},{y}"))
    }
}

pub(super) fn key(s: &str) -> &str {
    match s.split_once('_').map_or(s, |(_, k)| k) {
        "ENHANCE_DISTRICT_CAMPUS" => "campus_research_grants",
        "ENHANCE_DISTRICT_COMMERCIAL_HUB" => "commercial_hub_investment",
        "ENHANCE_DISTRICT_ENCAMPMENT" => "encampment_training",
        "ENHANCE_DISTRICT_HARBOR" => "harbor_shipping",
        "ENHANCE_DISTRICT_HOLY_SITE" => "holy_site_prayers",
        "ENHANCE_DISTRICT_INDUSTRIAL_ZONE" => "industrial_zone_logistics",
        "ENHANCE_DISTRICT_THEATER" => "theater_square_festival",
        "LAUNCH_EARTH_SATELLITE" => "earth_satellite",
        "LAUNCH_MOON_LANDING" => "moon_landing",
        "LAUNCH_MARS_BASE" => "mars_colony",
        "LAUNCH_EXOPLANET_EXPEDITION" => "exoplanet",
        "ORBITAL_LASER" => "lagrange_laser",
        "THEATER" => "theater_square",
        "WALLS" => "ancient_walls",
        "CASTLE" => "medieval_walls",
        "STAR_FORT" => "renaissance_walls",
        "FOSSIL_FUEL_POWER_PLANT" => "oil_power_plant",
        "POWER_PLANT" => "nuclear_power_plant",
        "THE_WHEEL" => "wheel",
        "GAMES_RECREATION" => "games_and_recreation",
        "DRAMA_POETRY" => "drama_and_poetry",
        k => k,
    }
}

impl Template {
    pub fn new(header: &Value, start: &Value) -> Result<Self, String> {
        if start["kind"] != "frame" || start["turn"] != 1 || start["step"] != 0 {
            return Err("wrong opening".into());
        }
        let setup: (crate::archive::Header, crate::archive::Opening) =
            serde_json::from_value(serde_json::json!([header, start]))
                .map_err(|e| e.to_string())?;
        let bytes = rkyv::to_bytes::<_, 4096>(&setup).map_err(|e| e.to_string())?;
        let (config, opening) =
            rkyv::check_archived_root::<(crate::archive::Header, crate::archive::Opening)>(&bytes)
                .map_err(|e| e.to_string())?;
        let sim = opening::load(config, opening)?;
        let mut base = sim.snapshot();
        let ids: Vec<_> = base.units().iter().map(|(id, _)| id).collect();
        let mut ctx = SimRuntime::setup();
        let mut w = base.world_mut(&mut ctx);
        for id in ids {
            w.remove_unit(id);
        }
        for i in 0..3404 {
            let p = PlotId::new(i);
            w.take_goody(p);
            w.remove_camp(p);
        }
        Ok(Self {
            base,
            owners: header["seats"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["owner"].as_u64().unwrap() as u32)
                .collect(),
        })
    }

    pub fn load(&self, f: &Frame) -> Result<Snapshot, String> {
        let r = self.base.rules();
        if f.sight.len() != 17 || f.tiles.len() != 3404 || f.tech.len() != 17 || f.civic.len() != 17
        {
            return Err("incomplete board or player accounts".into());
        }
        if f.units.iter().any(|u| !self.owners.contains(&u.owner))
            || f.cities
                .iter()
                .any(|c| !self.owners.contains(&c.2) || !self.owners.contains(&c.5))
            || f.land.iter().any(|p| !self.owners.contains(&p.1))
        {
            return Err("unknown native owner".into());
        }
        let mut state = self.base.clone();
        let mut cities = HashMap::new();
        let mut units = HashMap::new();
        let mut unknown: BTreeSet<_> = f.unknown.iter().cloned().collect();
        let mut ctx = SimRuntime::setup();
        let mut w = state.world_mut(&mut ctx);
        let eras = [
            Era::Ancient,
            Era::Classical,
            Era::Medieval,
            Era::Renaissance,
            Era::Industrial,
            Era::Modern,
            Era::Atomic,
            Era::Information,
            Era::Future,
        ];
        let (era, start, ages) = &f.ages;
        let era = eras
            .iter()
            .find(|e| format!("{e:?}").eq_ignore_ascii_case(key(era)))
            .ok_or("unknown world era")?;
        w.set_turn(*start);
        w.set_world_era(*era);
        w.set_turn(f.turn);
        for (owner, age) in ages.iter().enumerate() {
            w.set_age(
                seat(owner as u32),
                match age {
                    -1 => Age::Dark,
                    0 => Age::Normal,
                    1 => Age::Golden,
                    _ => return Err("invalid age".into()),
                },
            );
        }
        for &(a, b, met, war) in &f.contacts {
            if !self.owners.contains(&a) || !self.owners.contains(&b) || a >= b {
                return Err("invalid diplomatic pair".into());
            }
            let (a, b) = (seat(a), seat(b));
            if met {
                w.set_met(a, b);
            }
            if w.state().is_at_war(a, b) != war {
                w.set_war(a, b, war);
            }
        }
        for (i, &raw) in self.owners.iter().enumerate() {
            macro_rules! account {
                ($a:expr,$catalog:ident,$known:ident,$boosts:ident,$progress:ident,$queue:ident,$overflow:ident) => {
                    let a = &$a;
                    let actor = seat(raw);
                    let mut owned = c6_core::BitMask128::EMPTY;
                    let mut boosts = c6_core::BitMask128::EMPTY;
                    let resolve = |name: &str| {
                        r.$catalog
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .map(|d| d.kind)
                    };
                    for (name, known, boost, q8) in &a.values {
                        let Some(k) = resolve(name) else {
                            unknown.insert(name.clone());
                            continue;
                        };
                        if *known {
                            owned.insert(k.index());
                        }
                        if *boost {
                            boosts.insert(k.index());
                        }
                        w.$progress(actor, k.index(), q8 * TICK);
                    }
                    if let Some(items) = a.resolve_queue(resolve) {
                        w.$queue(actor, &items);
                    } else {
                        unknown.insert(format!("player/{raw}/{}/queue", stringify!($catalog)));
                    }
                    if let Some(value) = a.overflow {
                        w.$overflow(actor, value * TICK);
                    } else {
                        unknown.insert(format!("player/{raw}/{}/overflow", stringify!($catalog)));
                    }
                    w.$boosts(actor, boosts);
                    w.$known(seat(raw), owned);
                };
            }
            account!(
                f.tech[i],
                techs,
                set_techs,
                set_tech_boosts,
                set_tech_progress_precise,
                set_tech_queue,
                set_science_overflow_precise
            );
            account!(
                f.civic[i],
                civics,
                set_civics,
                set_civic_boosts,
                set_civic_progress_precise,
                set_civic_queue,
                set_culture_overflow_precise
            );
        }
        for (i, (t, feature, res, improvement, pillaged)) in f.tiles.iter().enumerate() {
            let p = PlotId::from_index(i);
            if w.state().board().feature(p) != Feature::Lake {
                opening::landscape(
                    &mut w,
                    p,
                    t.strip_prefix("TERRAIN_").ok_or("terrain")?,
                    feature.trim_start_matches("FEATURE_"),
                )?;
            }
            if res.is_none() {
                unknown.insert(format!("plot/{i}/resource"));
            }
            if improvement.is_none() {
                unknown.insert(format!("plot/{i}/improvement"));
            }
            if let Some(name) = res {
                if name.is_empty() {
                    w.set_resource(p, ResourceKind::NONE);
                } else if let Some(d) = r
                    .resources
                    .iter()
                    .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                {
                    w.set_resource(p, d.kind);
                } else {
                    unknown.insert(name.clone());
                }
            }
            match improvement.as_deref() {
                Some("IMPROVEMENT_GOODY_HUT") => w.place_village(p),
                Some("IMPROVEMENT_BARBARIAN_CAMP") => w.place_camp(p, f.turn),
                Some("") | None => {}
                Some(name) => {
                    if let Some(d) = r
                        .improvements
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                    {
                        w.set_improvement(p, d.kind);
                        if *pillaged {
                            w.set_improvement_pillaged(p, true);
                        }
                    } else {
                        unknown.insert(name.to_owned());
                    }
                }
            }
        }
        for &river in &f.named_rivers {
            w.set_river_named(river, true);
        }
        for &(index, name, owner) in &f.named_places {
            let p = coordinate(index % 74, index / 74)?;
            let region = w.state().board().territory(p).ok_or("unknown region")?;
            if !self.owners.contains(&owner)
                || name >= c6_rules::NamePool::Territory(region.class).count()
            {
                return Err("unknown territory name or owner".into());
            }
            if let Some(old) = region.name {
                if old != (name, seat(owner)) {
                    return Err("territory renamed".into());
                }
            } else {
                w.name_territory(p, seat(owner), name);
            }
        }
        for &(index, tier, pillaged) in &f.roads {
            let p = coordinate(index % 74, index / 74)?;
            let tiers = [
                RouteTier::Ancient,
                RouteTier::Classical,
                RouteTier::Industrial,
                RouteTier::Modern,
                RouteTier::Railroad,
            ];
            w.set_route(p, *tiers.get(tier).ok_or("unknown road tier")?);
            if pillaged {
                w.set_route_pillaged(p, true);
            }
        }
        let mut territory: HashMap<_, Vec<_>> = HashMap::new();
        for &(plot, raw, id) in &f.land {
            if plot >= 3404 {
                return Err(format!("land {plot}"));
            }
            territory
                .entry((raw, id))
                .or_default()
                .push(PlotId::new(plot));
        }
        for &(x, y, raw, population, id, founder, _, original) in &f.cities {
            let plot = coordinate(x, y)?;
            let owner = seat(raw);
            let plots = territory
                .remove(&(raw, id))
                .ok_or("missing city territory")?;
            if !plots.contains(&plot) {
                return Err(format!("city {raw}/{id} missing center"));
            }
            let city = w.insert_city(City {
                population,
                original_owner: seat(founder),
                is_original_capital: original,
                territory: plots,
                ..City::new(owner, plot, 0)
            });
            if cities.insert((owner, id), city).is_some() {
                return Err("duplicate city".into());
            }
        }
        // Insertion assigns a first city by default. Rebuild both links
        // after all cities exist, as a capital may have changed hands.
        for &raw in &self.owners {
            w.set_capital(seat(raw), CityId::NONE);
            w.set_original_capital(seat(raw), CityId::NONE);
        }
        for &(_, _, raw, _, id, founder, current, original) in &f.cities {
            let city = cities[&(seat(raw), id)];
            if current {
                w.set_capital(seat(raw), city);
            }
            if original {
                w.set_original_capital(seat(founder), city);
            }
        }
        if !territory.is_empty() {
            return Err("unbound territory".into());
        }
        for (i, _, name, completed) in &f.districts {
            let plot = coordinate(i % 74, i / 74)?;
            let Some(city) = w.state().board().city_owner(plot) else {
                return Err("unowned district".into());
            };
            if name == "DISTRICT_WONDER" {
                // The underlying district is complete even for an unfinished wonder.
                let Some(def) = f.wonders.get(i).and_then(|n| {
                    r.wonders
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(n)))
                }) else {
                    unknown.insert(format!("plot/{i}/wonder"));
                    continue;
                };
                w.place_wonder_site(c6_sim::state::WonderSite {
                    city,
                    plot,
                    kind: def.kind,
                    connections: [None; 2],
                });
                continue;
            }
            let Some(d) = r
                .districts
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key(name)))
            else {
                unknown.insert(name.clone());
                continue;
            };
            w.insert_district(District {
                id: DistrictId::NONE,
                kind: d.kind,
                city,
                plot,
                completed: *completed,
                pillaged: f.tiles[*i as usize].4,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
                hp: 0,
                max_hp: 0,
                outer_hp: 0,
                outer_max_hp: 0,
            });
        }
        for &(raw, local, ref name, site, damaged, era) in &f.buildings {
            let city = *cities
                .get(&(seat(raw), local))
                .ok_or("building without city")?;
            let plot = coordinate(site % 74, site / 74)?;
            if let Some(def) = r
                .buildings
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key(name)))
            {
                w.add_city_building(city, def.kind);
                w.add_city_building_plot(city, def.kind, plot);
                w.set_city_building_era(
                    city,
                    def.kind,
                    Some(*eras.get(era).ok_or("invalid building era")?),
                );
                if damaged {
                    w.set_city_building_pillaged(city, def.kind, true);
                }
            } else if let Some(def) = r
                .wonders
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key(name)))
            {
                w.complete_wonder(def.kind, city, plot);
                if damaged {
                    w.set_wonder_pillaged(plot, true);
                }
            } else {
                unknown.insert(name.clone());
            }
        }
        for sample in &f.units {
            if sample.activity.is_empty() {
                unknown.insert(format!("unit/{}/{}/activity", sample.owner, sample.id));
            }
            if (sample.x, sample.y) == (-9999, -9999) {
                continue;
            }
            let owner = seat(sample.owner);
            let Some(id) = sample.place(&mut w)? else {
                unknown.insert(sample.unit_key.clone());
                continue;
            };
            if units.insert((owner, sample.id), id).is_some() {
                return Err("duplicate unit".into());
            }
        }
        for &raw in &self.owners {
            let p = w.state().players().get(seat(raw)).unwrap();
            if raw < 15 && p.cities.is_empty() && p.units.is_empty() {
                w.set_alive(seat(raw), false);
            }
        }
        super::government::restore(&mut w, f).map_err(|e| e.to_string())?;
        super::governors::restore(&mut w, &cities, f).map_err(|e| e.to_string())?;
        for (&raw, (known, visible)) in self.owners.iter().zip(&f.sight) {
            let actor = seat(raw);
            w.clear_discovered(actor);
            w.clear_visible(actor);
            if known.iter().chain(visible).any(|&i| i >= 3404) {
                return Err("invalid sight plot".into());
            }
            for &i in known {
                let plot = PlotId::from_index(i);
                // Only use the static map in fog. Never grant knowledge
                // of an unseen improvement, current border or road.
                let memory = c6_sim::visibility::snapshot_plot_for_player(&self.base, actor, plot);
                w.remember_plot(actor, plot, memory);
            }
            for &i in visible {
                let plot = PlotId::from_index(i);
                let memory = c6_sim::visibility::snapshot_plot_for_player(w.state(), actor, plot);
                w.remember_plot(actor, plot, memory);
                w.set_plot_visible(actor, plot, true);
            }
            w.collect_exploration_regions(actor);
        }
        if f.random[1] > 10_000_000 {
            return Err("implausible RNG cursor".into());
        }
        let mut rng = StockRng::from_seed(w.state().seed());
        for _ in 0..f.random[1] {
            rng.advance();
        }
        if rng.seed() != f.random[0] {
            return Err("invalid RNG position".into());
        }
        w.set_gameplay_rng(rng);
        Ok(Snapshot {
            state,
            cities,
            units,
            unknown,
        })
    }
}

impl Sample {
    pub(super) fn place(&self, w: &mut WorldMut<'_>) -> Result<Option<UnitId>, String> {
        let r = w.rules();
        let Some(d) = r
            .units
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key(&self.unit_key)))
        else {
            return Ok(None);
        };
        let plot = coordinate(self.x as u32, self.y as u32)?;
        let mut u = c6_sim::world::fresh_unit(w.state(), seat(self.owner), d.kind, plot, None);
        u.formation = match self.rank {
            None | Some(-1 | 0) => c6_rules::MilitaryFormation::Single,
            Some(1) => c6_rules::MilitaryFormation::Corps,
            Some(2) => c6_rules::MilitaryFormation::Army,
            _ => return Err("invalid formation".into()),
        };
        if d.build_charges
            && let Some(charges) = self.builds
        {
            u.charges = charges;
        }
        u.hp = 100 - self.damage;
        u.movement = MovementPoints::from_q8(self.moves);
        u.attacks_remaining = self.attacks;
        u.fortified_turns = self.fortify;
        u.embarked = self.embarked == 1;
        // A held activity alone cannot distinguish Skip from a queued order.
        // With no queue information leave orders unresolved.
        Ok(Some(w.spawn_unit(u)))
    }
}

// Check the import itself independently of comparisons with a future save.
impl Snapshot {
    pub fn check_import(&self, f: &Frame) -> Result<(), String> {
        for &(x, y, raw, pop, native, founder, current, original) in &f.cities {
            let id = self.cities[&(seat(raw), native)];
            let c = self.state.cities().get(id).ok_or("missing imported city")?;
            if c.plot != coordinate(x, y)?
                || c.population != pop
                || c.owner != seat(raw)
                || c.original_owner != seat(founder)
                || (self.state.players().get(seat(raw)).unwrap().capital == id) != current
                || (self
                    .state
                    .players()
                    .get(seat(founder))
                    .unwrap()
                    .original_capital
                    == id)
                    != original
            {
                return Err(format!("city {raw}/{native} failed import"));
            }
        }
        for &(i, raw, native) in &f.land {
            let plot = PlotId::new(i);
            if self.state.board().city_owner(plot) != self.cities.get(&(seat(raw), native)).copied()
                || self.state.board().owner(plot) != Some(seat(raw))
            {
                return Err(format!("plot {i} changed owner during import"));
            }
        }
        for u in &f.units {
            if u.x == -9999 || self.unknown.contains(&u.unit_key) {
                continue;
            }
            let id = self.units[&(seat(u.owner), u.id)];
            let actual = self.state.units().get(id).ok_or("missing imported unit")?;
            if actual.plot != coordinate(u.x as u32, u.y as u32)?
                || actual.owner != seat(u.owner)
                || u.rank
                    .is_none_or(|n| n.max(0) as u8 != actual.formation as u8)
                || (self.state.rules().unit(actual.kind).build_charges
                    && u.builds != Some(actual.charges))
                || actual.hp != 100 - u.damage
                || actual.movement.q8() != u.moves
                || actual.attacks_remaining != u.attacks
                || actual.fortified_turns != u.fortify
                || actual.embarked != (u.embarked == 1)
            {
                return Err(format!("unit {}/{} changed during import", u.owner, u.id));
            }
        }
        Ok(())
    }
}
