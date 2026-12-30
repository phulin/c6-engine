//! Offline XP2 save-to-save checks. Only the opening supplies the static map
//! and stock configuration. Each later frame has its own entity namespace.
#[path = "native_replay/import.rs"]
mod import;
#[path = "windows_game/opening.rs"]
mod opening;
#[path = "native_replay/units.rs"]
mod units;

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let run = args
        .next()
        .ok_or("usage: native_replay RUN BOUNDARIES.jsonl")?;
    let mut index = BufReader::new(File::open(Path::new(&run).join("game.jsonl"))?).lines();
    let header: Value = serde_json::from_str(&index.next().ok_or("missing header")??)?;
    let start: Value = serde_json::from_str(&index.next().ok_or("missing opening")??)?;
    opening::validate(&header, &start)?;
    let mut saves =
        BufReader::new(File::open(args.next().ok_or("missing boundary stream")?)?).lines();
    let config: Value = serde_json::from_str(&saves.next().ok_or("missing save header")??)?;
    if config != header || !header["seed"].is_u64() {
        return Err("inconsistent scenario".into());
    }
    let template = Template::new(&header, &start);
    eprintln!("Unresolved in each import: {:?}", import::UNRESOLVED);
    let mut rows = BufReader::new(File::open(Path::new(&run).join("units.jsonl"))?)
        .lines()
        .map(|line| {
            line.map_err(|e| e.to_string())
                .and_then(|l| serde_json::from_str::<units::Action>(&l).map_err(|e| e.to_string()))
        });
    let mut action = rows.next().transpose()?;
    // units.jsonl is in return order and already includes finish_moves,
    // unit_command and unit_operation. Merge the other requests by event.
    let mut timeline = index.filter_map(|line| {
        let line = match line {
            Ok(s) => s,
            Err(e) => return Some(Err(e.to_string())),
        };
        if !line.contains(r#""kind":"action""#) || line.contains(r#""before":{"#) {
            return None;
        }
        Some(serde_json::from_str::<units::Request>(&line).map_err(|e| e.to_string()))
    });
    let mut request = timeline.next().transpose()?;
    let mut audit = units::Audit::default();
    let mut imported = 0;
    let mut failed = 0;
    let mut unknown = std::collections::BTreeSet::new();
    let mut previous: Option<(u64, units::Interval)> = None;
    for (n, line) in saves.enumerate() {
        let line = line?;
        let result = serde_json::from_str::<Frame>(&line)
            .map_err(|e| e.to_string())
            .and_then(|frame| {
                let snapshot = template.load(&frame)?;
                snapshot.check_import(&frame)?;
                Ok::<_, String>((frame, snapshot))
            });
        let (frame, snapshot) = match result {
            Ok(s) => s,
            Err(error) => {
                failed += 1;
                eprintln!("seed {} save {n}: {error}", header["seed"]);
                previous = None;
                continue;
            }
        };
        imported += 1;
        unknown.extend(snapshot.unknown.iter().cloned());
        loop {
            let at = action.as_ref().map_or(u64::MAX, |a| a.result_index);
            let other = request.as_ref().map_or(u64::MAX, |r| r.event_index);
            if other.min(at) >= frame.event_index {
                break;
            }
            if other < at {
                let row = request.take().unwrap();
                if let Some((first, interval)) = &mut previous
                    && row.event_index > *first
                {
                    interval.request(&row, &mut audit);
                } else {
                    audit.requests.entry(row.name).or_default().skipped += 1;
                }
                request = timeline.next().transpose()?;
                continue;
            }
            let a = action.as_ref().unwrap();
            if let Some((first, interval)) = &mut previous
                && a.event_index > *first
            {
                interval.apply(a, &mut audit);
            } else {
                audit.actions.entry(a.name.clone()).or_default().skipped += 1;
            }
            action = rows.next().transpose()?;
        }
        if let Some((_, interval)) = previous.take() {
            interval.compare(&frame, &mut audit);
        }
        previous = Some((frame.event_index, units::Interval::new(snapshot)));
    }
    while let Some(a) = action {
        audit.actions.entry(a.name).or_default().skipped += 1;
        action = rows.next().transpose()?;
    }
    while let Some(row) = request {
        audit.requests.entry(row.name).or_default().skipped += 1;
        request = timeline.next().transpose()?;
    }
    for (name, c) in &audit.requests {
        println!("request {name} {c:?}");
    }
    let mut total = units::Counts::default();
    for (name, c) in &audit.actions {
        println!("{name} {c:?}");
        total.compared += c.compared;
        total.failed += c.failed;
        total.unknown += c.unknown;
        total.unsupported += c.unsupported;
        total.skipped += c.skipped;
    }
    println!(
        "seed {} imported {imported}, failed {failed}, unknown definitions {unknown:?}",
        header["seed"]
    );
    println!(
        "intervals {} without checks {} fields {:?}",
        audit.intervals, audit.uncovered, audit.boundaries
    );
    println!("records {} {total:?}", total.total());
    if imported == 0
        || failed > 0
        || audit.intervals == 0
        || audit.uncovered > 0
        || audit.boundaries.compared == 0
        || total.compared == 0
        || audit.requests.values().any(|c| c.failed > 0)
        || total.failed + audit.boundaries.failed > 0
    {
        return Err("incomplete or divergent replay".into());
    }
    Ok(())
}
