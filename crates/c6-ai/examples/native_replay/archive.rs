//! Private, disposable index for the continuous Windows comparison.
//! The collector remains the authority for all native observations.
use crate::{Result, import::Sample};
use memmap2::Mmap;
use rkyv::{Archive, Serialize};
use serde::Deserialize;
use std::{fs::File, io::Write, path::Path, sync::Arc};

const MAGIC: &[u8; 8] = b"C6XP2\0\0\x03";

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Seat {
    pub owner: u32,
    pub team: u32,
    pub civ: String,
    pub leader: String,
    pub major: bool,
    pub human: bool,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Header {
    pub schema: String,
    pub seed: u64,
    pub map_seed: u64,
    pub seats: Vec<Seat>,
    pub speed: String,
    #[serde(default)]
    pub installed: bool,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Research {
    pub techs: Vec<(String, i32, Vec<String>)>,
    pub civics: Vec<(String, i32, Vec<String>)>,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Opening {
    pub agendas: [String; 6],
    pub plots: Vec<(String, String, u8, String, u8, u8, bool, u16)>,
    pub lowlands: Vec<(u32, u8)>,
    pub melting_ice: Vec<(u32, u8)>,
    pub volcanoes: Vec<(u32, bool, i32)>,
    pub territories: Vec<(String, Vec<u32>, Option<(u16, u32)>)>,
    pub rivers: Vec<(bool, Vec<u32>, Vec<u32>, Vec<(u32, u32)>)>,
    pub research: Research,
    pub random: [u32; 2],
    pub units: Vec<Unit>,
}

#[derive(Archive, Serialize, Deserialize, rkyv::Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug, PartialEq))]
#[derive(PartialEq)]
pub struct Unit {
    pub owner: u32,
    pub id: u32,
    pub r#type: u32,
    pub x: i32,
    pub y: i32,
    pub damage: i16,
    pub fortify: u8,
    pub moves: u32,
    pub attacks: u8,
    pub embarked: u8,
    pub activity: String,
    #[serde(default)]
    pub unit_key: String,
    pub queue: Option<u32>,
    pub front: Option<i32>,
    pub max_moves: Option<u32>,
    pub max_attacks: Option<u8>,
}
impl ArchivedUnit {
    pub fn matches(&self, other: &Unit) -> bool {
        let own: Unit = rkyv::Deserialize::deserialize(self, &mut rkyv::Infallible).unwrap();
        own == *other
    }
    pub fn values(&self) -> [i64; 6] {
        [
            if self.x < 0 {
                -1
            } else {
                i64::from(self.x + 74 * self.y)
            },
            self.moves.into(),
            self.attacks.into(),
            self.damage.into(),
            self.embarked.into(),
            self.fortify.into(),
        ]
    }
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Camp {
    pub x: u32,
    pub y: u32,
    pub requests: Vec<String>,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Roster {
    pub selected: Option<u32>,
    pub random: [u32; 2],
    pub units: Vec<Unit>,
    pub unit_count: u32,
    pub cities: Vec<(u32, u32, u32, u16, u32)>,
    pub camps: Vec<Camp>,
    pub civic_queues: Vec<Vec<String>>,
}

// Keep the independent DLL roster and save observations separate. Comparing
// one against the other at conversion time would lose the simulator check.
#[derive(Archive, Serialize)]
#[archive(check_bytes)]
pub struct Checkpoint {
    pub row: u32,
    pub step: u32,
    pub turn: u32,
    pub file: String,
    pub terminal: bool,
    pub roster: Roster,
    pub units: Vec<Sample>,
    pub cities: Vec<(u32, u32, u32, u16, u32, u32, bool, bool)>,
    pub production: Vec<(u32, u32, String, i32)>,
    pub focus: Vec<(u32, u32, u8, u8)>,
    pub governors: [crate::governors::Roster; 6],
}

#[derive(Archive, Serialize, Deserialize, Default)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Parameters {
    pub wire: Option<String>,
    pub item: Option<String>,
    pub flags: Option<i64>,
    pub x: Option<i64>,
    pub y: Option<i64>,
    pub component: Option<i64>,
    pub target_owner: Option<i64>,
    pub target_id: Option<i64>,
    pub formation: Option<i64>,
    pub purchase_mode: Option<i64>,
    pub yield_index: Option<i64>,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Item {
    pub from: u32,
    pub to: u32,
    pub duration: u32,
    pub amount: Option<i64>,
    pub r#type: String,
    pub subtype: String,
    pub parameters: String,
    pub resource: Option<String>,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
#[serde(untagged)]
pub enum Target {
    Name(String),
    Index(i64),
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Ballot {
    pub owner: u32,
    pub issue: String,
    pub support: bool,
    pub target: Option<Target>,
    pub votes: u32,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Operation {
    pub before: Option<Box<Unit>>,
    pub parameters: Option<Box<Parameters>>,
    pub handler: Option<i32>,
    pub append: Option<i32>,
    pub mode: Option<i32>,
    pub hash: Option<String>,
    #[serde(default, deserialize_with = "fields")]
    pub fields: Vec<(u32, i64)>,
    pub processed_at: Option<u32>,
    pub city: Option<i64>,
    pub city_owner: Option<i64>,
    pub promotion: Option<i64>,
    pub origin_x: Option<i64>,
    pub origin_y: Option<i64>,
    pub items: Option<Vec<Item>>,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Outcome {
    pub action: u64,
    pub after: Option<Box<Unit>>,
    pub starts: Option<Vec<u64>>,
}

impl ArchivedOutcome {
    pub fn sample(&self) -> Result<&ArchivedUnit> {
        self.after
            .as_deref()
            .ok_or_else(|| "missing unit result".into())
    }
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Draw {
    pub seed: u32,
    pub draw: u32,
    pub bound: u32,
    pub purpose: String,
    pub source: String,
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
pub struct Work {
    pub building: u32,
    pub creator: u32,
    pub work: u32,
    pub x: u32,
    pub y: u32,
}

// Keep the large operation payload out of the fixed stride of the timeline.
#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
#[archive_attr(derive(Debug))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Frame,
    Draw(Draw),
    Phase,
    Selection,
    Action(Box<Operation>),
    Result(Outcome),
    Input,
    Reaction,
    ReactionEnd,
    Unlock,
    Clear,
    Review,
    WorkCreated(Work),
    Grant {
        titles: u32,
    },
    Effect(Box<Operation>),
    Congress {
        ballots: Vec<Ballot>,
    },
    Footer {
        winner: u32,
        frames: u32,
        condition: String,
    },
}

#[derive(Archive, Serialize, Deserialize)]
#[archive(check_bytes)]
pub struct Event {
    #[serde(flatten)]
    pub kind: Kind,
    pub event_index: u64,
    pub turn: u32,
    #[serde(default)] // Work creation observations have no player step.
    pub step: u32,
    pub name: Option<String>,
    pub phase: Option<String>,
    pub type_key: Option<String>,
    pub unit_key: Option<String>,
    pub key: Option<String>,
    pub civic: Option<String>,
    pub owner: Option<u32>,
    pub unit: Option<u32>,
    pub calls: Option<u32>,
    pub scope: Option<u32>,
    pub parent_action: Option<u32>,
    pub choice: Option<i64>,
    pub arg: Option<i64>,
    pub flag: Option<i32>,
    #[serde(default)]
    pub callers: Vec<String>,
    pub topic: Option<String>,
    pub target: Option<i64>,
    pub requester: Option<i64>,
    pub answer: Option<i64>,
    pub accept: Option<bool>,
}

fn fields<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<(u32, i64)>, D::Error> {
    std::collections::BTreeMap::<String, i64>::deserialize(d)?
        .into_iter()
        .map(|(k, v)| {
            Ok((
                u32::from_str_radix(&k, 16).map_err(serde::de::Error::custom)?,
                v,
            ))
        })
        .collect()
}

impl ArchivedEvent {
    pub fn operation(&self) -> Result<&ArchivedOperation> {
        match &self.kind {
            ArchivedKind::Action(op) | ArchivedKind::Effect(op) => Ok(op),
            _ => Err(format!("expected operation at {}", self.event_index).into()),
        }
    }
    pub fn field(&self, key: u32) -> Option<i64> {
        self.operation()
            .ok()?
            .fields
            .iter()
            .find(|f| f.0 == key)
            .map(|f| f.1)
    }
    pub fn before(&self) -> Result<&ArchivedUnit> {
        self.operation()?
            .before
            .as_deref()
            .ok_or_else(|| "missing unit sample".into())
    }
    pub fn params(&self) -> Result<&ArchivedParameters> {
        self.operation()?
            .parameters
            .as_deref()
            .ok_or_else(|| "missing parameters".into())
    }
}
impl std::fmt::Display for ArchivedEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} {} at event {}",
            self.kind,
            self.name.as_deref().unwrap_or(""),
            self.event_index
        )
    }
}

#[derive(Archive, Serialize, Default)]
#[archive(check_bytes)]
pub struct Replay {
    pub setup: Option<(Header, Opening, Vec<Vec<String>>, Vec<Vec<String>>)>,
    pub events: Vec<Event>,
    pub checkpoints: Vec<Checkpoint>,
}

pub struct Recording(Storage);
enum Storage {
    Mapped(Mmap),
    Interval(rkyv::AlignedVec),
}
impl Recording {
    pub fn interval(events: Vec<Event>) -> Result<Arc<Self>> {
        let data = Replay {
            events,
            ..Default::default()
        };
        Ok(Arc::new(Self(Storage::Interval(
            rkyv::to_bytes::<_, 4096>(&data)?,
        ))))
    }
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        let file = File::open(path)?;
        // Published archives are immutable. Conversion replaces the file by rename.
        let map = unsafe { Mmap::map(&file)? };
        if !map.starts_with(MAGIC) {
            return Err("wrong replay version, run --compile again".into());
        }
        rkyv::check_archived_root::<Replay>(&map[8..])
            .map_err(|e| format!("invalid replay: {e}"))?;
        Ok(Arc::new(Self(Storage::Mapped(map))))
    }
}
impl std::ops::Deref for Recording {
    type Target = ArchivedReplay;
    fn deref(&self) -> &Self::Target {
        let bytes = match &self.0 {
            Storage::Mapped(m) => &m[8..],
            Storage::Interval(v) => &v[..],
        };
        // Both variants are immutable after validation or serialization.
        unsafe { rkyv::archived_root::<Replay>(bytes) }
    }
}

pub fn compile(dir: &Path, boundary: &Path) -> Result<()> {
    let mut rows = crate::rows::<serde_json::Value>(&dir.join("game.jsonl"))?;
    let header = rows.next().ok_or("no header")??;
    if header["replay_version"] != 2 {
        return Err("expected replay version 2".into());
    }
    let mut saves = crate::boundaries(boundary, &header)?;
    let mut replay = Replay::default();
    for row in rows {
        let row = row?;
        // ChangeGovernorPoints reports negative deltas too, but only
        // positive ones actually grant titles.
        if row["kind"] == "grant" && row["titles"].as_i64().is_some_and(|n| n <= 0) {
            continue;
        }
        if row["name"] == "player_operation"
            && row["type_key"] == "BRIBE_CLAN"
            && row.get("processed_at").is_none()
        {
            return Err("missing player operation outcome".into());
        }
        if row["kind"] == "frame" {
            let f = saves.next().ok_or("missing boundary")??;
            if row["event_index"] != f.event_index
                || row["file"] != f.file
                || row["turn"] != f.turn
                || row["step"] != f.step
                || row["terminal"] != f.terminal
            {
                return Err(format!("wrong save at {}", row["file"]).into());
            }
            if replay.setup.is_none() {
                if !replay.events.is_empty() || f.step != 0 || f.turn != 1 {
                    return Err("wrong opening".into());
                }
                let queues = |accounts: Vec<crate::import::Account>| {
                    accounts
                        .into_iter()
                        .take(6)
                        .map(|a| a.queue.ok_or("missing opening queue"))
                        .collect::<std::result::Result<Vec<_>, _>>()
                };
                replay.setup = Some((
                    serde_json::from_value(header.clone())?,
                    serde_json::from_value(row.clone())?,
                    queues(f.tech)?,
                    queues(f.civic)?,
                ));
            }
            replay.checkpoints.push(Checkpoint {
                row: replay.events.len().try_into()?,
                turn: f.turn,
                step: f.step,
                file: f.file,
                terminal: f.terminal,
                roster: serde_json::from_value(row.clone())?,
                units: f.units,
                cities: f.cities,
                production: f.production.ok_or("missing production inventory")?,
                focus: f.focus,
                governors: f.governors,
            });
        }
        let event = serde_json::from_value(row)
            .map_err(|e| format!("row {}: {e}", replay.events.len() + 2))?;
        replay.events.push(event);
    }
    if replay.setup.is_none() || saves.next().is_some() {
        return Err("wrong number of saves".into());
    }
    let bytes = rkyv::to_bytes::<_, 65536>(&replay)?;
    let tmp = dir.join(format!("game.c6replay.{}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    file.write_all(MAGIC)?;
    file.write_all(&bytes)?;
    drop(file);
    let path = dir.join("game.c6replay");
    std::fs::rename(tmp, &path)?;
    println!(
        "{}: {} rows, {} frames, {} bytes",
        path.display(),
        replay.events.len(),
        replay.checkpoints.len(),
        bytes.len() + 8
    );
    Ok(())
}
