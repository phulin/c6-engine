use super::{opening, seat};
use c6_core::{
    CityId, DistrictId, EntityId, MovementPoints, PlayerId, PlotId, ResourceKind, StockRng, UnitId,
};
use c6_rules::{CompiledRules, Feature};
use c6_sim::{
    SimRuntime, WorldMut,
    state::{City, District, GameState, income::TICK},
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

#[derive(Deserialize)]
pub struct Frame {
    turn: u32,
    random: [u32; 2],
    units: Vec<Sample>,
    cities: Vec<(u32, u32, u32, u16, u32, u32, bool, bool)>,
    land: Vec<(u32, u32, u32)>,
    wonders: HashMap<u32, String>,
    districts: Vec<(u32, u32, String, bool)>,
    tiles: Vec<(String, String, Option<String>, Option<String>, bool)>,
    tech: Vec<Account>,
    civic: Vec<Account>,
    unknown: Vec<String>,
}

#[derive(Deserialize)]
struct Account {
    values: Vec<(String, bool, bool, i64)>,
    queue: Option<Vec<String>>,
    overflow: Option<i64>,
}

#[derive(Deserialize)]
struct Sample {
    owner: u32,
    id: u32,
    unit_key: String,
    x: i32,
    y: i32,
    activity: String,
    moves: u32,
    damage: i16,
    attacks: u8,
    embarked: u8,
    fortify: u8,
}

// The closed list of imported fields above is intentional. Storage required by
// GameState outside it is scratch and must never be compared or used to certify
// a dependent command. An absent account is distinct from a zero balance.
pub const UNRESOLVED: &[&str] = &[
    "phase, controller cursor and pending choices",
    "player survival, era, economy, policies, governors, religion, research grants and diplomacy",
    "visibility, memory, espionage, gossip and contacts",
    "city production, buildings, loyalty, workers, damage and founding history",
    "district health, costs, progress, wonder completion and trade routes",
    "unit orders, promotions, formations, charges, fuel, experience, religion and movement modifiers",
    "climate, routes, tribal history, great people, congress and victory",
];

pub struct Snapshot {
    state: GameState,
    cities: HashMap<(PlayerId, u32), CityId>,
    units: HashMap<(PlayerId, u32), UnitId>,
    pub unknown: BTreeSet<String>,
}

pub struct Template {
    base: GameState,
    rules: &'static CompiledRules,
    owners: Vec<u32>,
}

fn coordinate(x: u32, y: u32) -> Result<PlotId, String> {
    if x < 74 && y < 46 {
        Ok(PlotId::new(y * 74 + x))
    } else {
        Err(format!("invalid plot {x},{y}"))
    }
}

fn key(s: &str) -> &str {
    match s.split_once('_').map_or(s, |(_, k)| k) {
        "THEATER" => "theater_square",
        "THE_WHEEL" => "wheel",
        "GAMES_RECREATION" => "games_and_recreation",
        "DRAMA_POETRY" => "drama_and_poetry",
        k => k,
    }
}

impl Template {
    pub fn new(header: &Value, start: &Value) -> Self {
        let sim = opening::load(header, start);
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
        Self {
            base,
            rules: c6_rules::Content::default().compiled(),
            owners: header["seats"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["owner"].as_u64().unwrap() as u32)
                .collect(),
        }
    }

    pub fn load(&self, f: &Frame) -> Result<Snapshot, String> {
        let r = self.rules;
        if f.tiles.len() != 3404 || f.tech.len() != 17 || f.civic.len() != 17 {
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
        w.set_turn(f.turn);
        for (i, &raw) in self.owners.iter().enumerate() {
            macro_rules! account {
                ($a:expr,$catalog:ident,$boosts:ident,$progress:ident,$queue:ident,$overflow:ident) => {
                    let a = &$a;
                    let owned = w.edit_player(seat(raw), |p| {
                        let mut owned = c6_core::BitMask128::EMPTY;
                        p.$boosts = Default::default();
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
                                p.$boosts.insert(k.index());
                            }
                            p.$progress(k.index(), q8 * TICK);
                        }
                        if let Some(items) = a
                            .queue
                            .as_ref()
                            .and_then(|q| q.iter().map(|n| resolve(n)).collect::<Option<Vec<_>>>())
                        {
                            p.$queue(&items);
                        } else {
                            unknown.insert(format!("player/{raw}/{}/queue", stringify!($catalog)));
                        }
                        if let Some(value) = a.overflow {
                            p.$overflow(value * TICK);
                        } else {
                            unknown
                                .insert(format!("player/{raw}/{}/overflow", stringify!($catalog)));
                        }
                        owned
                    });
                    w.edit_player_facts(seat(raw), |p| p.$catalog = owned);
                };
            }
            account!(
                f.tech[i],
                techs,
                tech_boosts,
                set_tech_progress_precise,
                set_tech_queue,
                set_science_overflow_precise
            );
            account!(
                f.civic[i],
                civics,
                civic_boosts,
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
            w.edit_player_facts(seat(raw), |facts| facts.capital = CityId::NONE);
            w.edit_player(seat(raw), |p| {
                p.original_capital = CityId::NONE;
            });
        }
        for &(_, _, raw, _, id, founder, current, original) in &f.cities {
            let city = cities[&(seat(raw), id)];
            if current {
                w.edit_player_facts(seat(raw), |facts| facts.capital = city);
            }
            if original {
                w.edit_player(seat(founder), |player| player.original_capital = city);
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
        *w.gameplay_rng() = rng;
        Ok(Snapshot {
            state,
            cities,
            units,
            unknown,
        })
    }
}

impl Sample {
    fn place(&self, w: &mut WorldMut<'_>) -> Result<Option<UnitId>, String> {
        let r = w.rules();
        let Some(d) = r
            .units
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(key(&self.unit_key)))
        else {
            return Ok(None);
        };
        let plot = coordinate(self.x as u32, self.y as u32)?;
        let mut u = c6_sim::world::fresh_unit(r, w.state(), seat(self.owner), d.kind, plot, None);
        u.hp = 100 - self.damage;
        u.movement = MovementPoints::from_q8(self.moves);
        u.attacks_remaining = self.attacks;
        u.fortified_turns = self.fortify;
        u.embarked = self.embarked == 1;
        // A held activity alone cannot distinguish Skip from a queued order.
        // With no queue information leave standing_order unresolved.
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
