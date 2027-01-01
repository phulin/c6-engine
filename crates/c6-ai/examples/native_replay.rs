//! Independent XP2 interval comparisons. See scripts/native/windows/replay.md.
#[path = "native_replay/archive.rs"]
mod archive;
#[path = "native_replay/government.rs"]
mod government;
#[path = "native_replay/governors.rs"]
mod governors;
#[path = "native_replay/import.rs"]
mod import;
#[path = "native_replay/opening.rs"]
mod opening;

#[path = "native/recruit.rs"]
mod recruit;
use c6_core::{PlayerId, PlotId};
use import::{Frame, Template};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

fn plot(v: &Value) -> PlotId {
    PlotId::new((v["x"].as_u64().unwrap() + 74 * v["y"].as_u64().unwrap()) as u32)
}

fn seat(raw: u32) -> PlayerId {
    PlayerId::new(match raw {
        63 => 15,
        62 => 16,
        0..=14 => raw,
        _ => unreachable!("checked seat"),
    })
}

#[path = "native_replay/compare.rs"]
mod compare;
#[path = "native_replay/orders.rs"]
mod orders;

use compare::{Call, Report};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
struct Route {
    action: Option<u64>,
    path: Option<Vec<[i64; 5]>>,
}

fn rows<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<impl Iterator<Item = Result<T>> + use<T>> {
    Ok(BufReader::new(File::open(path)?)
        .lines()
        .enumerate()
        .map(|(n, l)| Ok(serde_json::from_str(&l?).map_err(|e| format!("line {}: {e}", n + 1))?)))
}

// Only the header is untyped. Decode saves directly into their records
// without constructing a JSON object tree for each turn.
fn boundaries(path: &Path, header: &Value) -> Result<impl Iterator<Item = Result<Frame>> + use<>> {
    let mut saves = BufReader::new(File::open(path)?).lines();
    if serde_json::from_str::<Value>(&saves.next().ok_or("missing boundary header")??)? != *header {
        return Err("wrong boundary header".into());
    }
    Ok(saves.enumerate().map(|(n, line)| {
        Ok(serde_json::from_str(&line?).map_err(|e| format!("boundary line {}: {e}", n + 2))?)
    }))
}

fn frame(
    row: Result<Frame>,
    index: &Value,
    template: &Template,
) -> Result<(Frame, import::Snapshot)> {
    let f = row?;
    if index["kind"] != "frame"
        || index["event_index"] != f.event_index
        || index["step"] != f.step
        || index["file"] != f.file
        || index["turn"] != f.turn
        || index["terminal"] != f.terminal
    {
        return Err(format!("wrong save at {}", index["file"]).into());
    }
    let snapshot = template.load(&f)?;
    snapshot.check_import(&f)?;
    Ok((f, snapshot))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|a| a == "--compile") {
        args.next();
        let dir = std::path::PathBuf::from(args.next().ok_or("--compile RUN [BOUNDARIES]")?);
        return archive::compile(
            &dir,
            &args
                .next()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| dir.join("boundaries.jsonl")),
        );
    }
    if args.peek().map(String::as_str) == Some("--from-start") {
        args.next();
        return compare::continuous::run(args);
    }
    let run = args
        .next()
        .ok_or("usage: native_replay RUN BOUNDARIES.jsonl [ROUTES.jsonl]")?;
    let run = Path::new(&run);
    let mut index = rows::<Value>(&run.join("game.jsonl"))?;
    let header = index.next().ok_or("missing header")??;
    let mut start = index.next().ok_or("missing opening")??;
    let boundary = args.next().ok_or("missing boundaries")?;
    let mut saves = boundaries(Path::new(&boundary), &header)?;
    let seed = header["seed"].as_u64().ok_or("missing seed")?;
    let template = Template::new(&header, &start)?;
    let mut calls = rows::<Call>(&run.join("units.jsonl"))?.peekable();
    let mut draws = BufReader::new(File::open(run.join("draws.txt"))?)
        .lines()
        .map(|line| -> Result<_> {
            let line = line?;
            let mut cols = line.split_whitespace();
            let mut next = || -> Result<u32> { Ok(cols.next().ok_or("short draw")?.parse()?) };
            Ok((u64::from(next()?), [next()?, next()?], next()?))
        })
        .peekable();
    let mut routes = HashMap::new();
    if let Some(path) = args.next() {
        for line in rows::<Route>(Path::new(&path))? {
            if let Route {
                action: Some(id),
                path: Some(path),
            } = line?
            {
                routes.entry(id).or_insert(path);
            }
        }
        if routes.is_empty() {
            return Err("empty routes".into());
        }
    }
    let mut report = Report::new(seed);
    let mut previous = None;
    let mut unknown = BTreeSet::new();
    let mut broken = 0;
    let mut total = 0;
    loop {
        let current = match frame(saves.next().ok_or("missing save")?, &start, &template) {
            Ok((f, s)) => {
                unknown.extend(s.unknown.iter().cloned());
                Some((f, s))
            }
            Err(error) => {
                eprintln!("seed {seed} save {total}: {error}");
                broken += 1;
                None
            }
        };
        if total > 0 {
            let end = start["event_index"].as_u64().ok_or("missing event")?;
            let mut units = vec![];
            while calls
                .peek()
                .is_some_and(|r| r.as_ref().map_or(true, |c| c.result_index < end))
            {
                units.push(calls.next().unwrap()?);
            }
            let mut random = vec![];
            while draws
                .peek()
                .is_some_and(|r| r.as_ref().map_or(true, |d| d.0 < end))
            {
                random.push(draws.next().unwrap()?);
            }
            if let (Some((left, snapshot, actions)), Some((right, _))) = (previous.take(), &current)
            {
                compare::interval(
                    &mut report,
                    left,
                    snapshot,
                    right,
                    actions,
                    units,
                    random,
                    &routes,
                )?;
            } else {
                report.skipped += 1;
            }
        }
        total += 1;
        if start["terminal"] == true {
            break;
        }
        let mut actions = vec![];
        loop {
            start = index.next().ok_or("missing terminal frame")??;
            if start["kind"] == "frame" {
                break;
            }
            actions.push(start);
        }
        previous = current.map(|(f, s)| (f, s, actions));
    }
    if saves.next().is_some() || calls.next().is_some() || draws.next().is_some() {
        return Err("unconsumed records after terminal".into());
    }
    eprintln!(
        "seed {seed} saves {total}, broken {broken}, unresolved {:?}, unknown definitions {:?}",
        import::UNRESOLVED,
        unknown
    );
    report.finish(broken)
}
