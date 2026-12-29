//! The screener: which stored series meet a condition on their newest bar.
//!
//! A condition is a formula ([`speedycharts_ta::formula`]) that is 1 or 0, such as
//! `rsi(close, 14) < 30 and close > sma(close, 200)`. It runs over a series' whole history,
//! prepared as the chart prepares it ([`mod@bars`]), so its values are the chart's.

pub mod bars;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use speedycharts_model::Bars;
use speedycharts_store::{BarStore, SeriesKey};
use speedycharts_ta::formula::{self, Formula, Other};
use speedycharts_ta::{Bar, Indicator};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Values shown beside each match, at most.
pub const MAX_SHOWN: usize = 3;
/// A series this far behind the newest one is old: delisted, or not fetched lately.
const OLD_SECS: i64 = 10 * 86_400;

/// A stored series to read.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    /// What the caller knows it by; comes back in [`Match::id`].
    pub id: String,
    pub source: String,
    pub instrument: String,
    /// As stored.
    pub timeframe: String,
    pub exchange: String,
    pub utc_offset_secs: i64,
    /// Start of its newest bar.
    pub last: i64,
    /// Its prices are as traded: adjust them for splits.
    pub adjust: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub condition: String,
    /// A formula whose lines are shown beside each match; may be empty.
    pub show: String,
    /// The timeframe to test in; longer than a series' own, it is built up from that.
    pub timeframe: String,
    pub series: Vec<Series>,
    /// Other symbols the formulas name. Their `id` is the name as written.
    pub symbols: Vec<Series>,
    /// Test old series as well.
    pub include_old: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Match {
    pub id: String,
    pub close: f64,
    /// From the bar before, in percent.
    pub change: Option<f64>,
    /// Start of the bar tested.
    pub time: i64,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Default, Serialize)]
pub struct Outcome {
    pub matches: Vec<Match>,
    /// The names of [`Match::values`].
    pub names: Vec<String>,
    /// Series that gave a yes or a no.
    pub tested: usize,
    /// Series whose newest bar has no answer, mostly for want of history.
    pub unknown: usize,
    /// Series left out as old.
    pub old: usize,
    /// Series that could not be read, and the first reason.
    pub failed: usize,
    pub error: Option<String>,
    /// Ended early by the caller.
    pub stopped: bool,
}

enum Answer {
    Yes(Match),
    No,
    Unknown,
}

fn load(store: &dyn BarStore, s: &Series, timeframe: &str) -> Result<Bars, String> {
    let key = SeriesKey::new(&s.source, &s.instrument, &s.timeframe);
    let mut b = store.read(&key, None, None).map_err(|e| e.to_string())?;
    if s.adjust {
        bars::adjust_splits(&mut b);
    }
    if s.timeframe.eq_ignore_ascii_case(timeframe)
        && s.timeframe.ends_with('M') == timeframe.ends_with('M')
    {
        return Ok(b);
    }
    bars::resample(&b, timeframe, s.utc_offset_secs, &s.exchange)
        .ok_or_else(|| format!("'{timeframe}' is not a timeframe"))
}

fn compile(text: &str, others: &HashMap<&str, Arc<Other>>) -> Result<formula::Program, String> {
    let p = formula::compile(text, &[], &|n| others.get(n).cloned()).map_err(|e| e.to_string())?;
    match p.symbols.iter().find(|s| !others.contains_key(s.as_str())) {
        Some(s) => Err(format!("there is no stored symbol '{s}'")),
        None => Ok(p),
    }
}

/// Run fresh copies of the formulas over the bars and look at the last one.
fn test(id: &str, b: &Bars, condition: &Formula, show: Option<&Formula>) -> Result<Answer, String> {
    let Some(end) = b.len().checked_sub(1) else {
        return Ok(Answer::Unknown);
    };
    let last = |f: &Formula| {
        let mut f = f.clone();
        let mut out = vec![f64::NAN; f.outputs()];
        for i in 0..=end {
            f.update(&Bar::of(b, i), &mut out);
        }
        out
    };
    let yes = last(condition)[0];
    if yes.is_nan() {
        return Ok(Answer::Unknown);
    }
    if yes == 0.0 {
        return Ok(Answer::No);
    }
    if yes != 1.0 {
        return Err(format!(
            "The condition gives a number ({yes:.4} for {id}), not a yes or no. Compare it with something, as in rsi(close, 14) < 30"
        ));
    }
    let known = |v: f64| Some(v).filter(|v| v.is_finite());
    Ok(Answer::Yes(Match {
        id: id.to_string(),
        close: b.close[end],
        change: end
            .checked_sub(1)
            .and_then(|p| known((b.close[end] / b.close[p] - 1.0) * 100.0)),
        time: b.time[end],
        values: show.map_or_else(Vec::new, |f| last(f).into_iter().map(known).collect()),
    }))
}

/// Test every series, on several threads. `progress` hears how many are done, a few times a
/// second; `stop` is asked before each series.
pub fn screen(
    store: &(dyn BarStore + Sync),
    r: &Request,
    stop: &(dyn Fn() -> bool + Sync),
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Outcome, String> {
    let mut others = HashMap::new();
    for s in &r.symbols {
        let b = load(store, s, &r.timeframe).map_err(|e| format!("{}: {e}", s.id))?;
        others.insert(s.id.as_str(), Arc::new(Other::new(b)));
    }
    let condition = compile(&r.condition, &others)?;
    if condition.names.len() != 1 {
        return Err("A condition is one test: join several with 'and' or 'or'".into());
    }
    let condition = condition.formula;
    let (show, names) = if r.show.trim().is_empty() {
        (None, Vec::new())
    } else {
        let p = compile(&r.show, &others).map_err(|e| format!("Values to show: {e}"))?;
        if p.names.len() > MAX_SHOWN {
            return Err(format!("At most {MAX_SHOWN} values can be shown"));
        }
        (Some(p.formula), p.names)
    };

    let newest = r.series.iter().map(|s| s.last).max().unwrap_or(0);
    let fresh = |s: &&Series| {
        // A bar is stamped with its start, so a month's may be a month old.
        let own = bars::seconds(&s.timeframe).unwrap_or(0);
        r.include_old || newest - s.last <= OLD_SECS + own
    };
    let todo: Vec<&Series> = r.series.iter().filter(fresh).collect();
    let mut out = Outcome {
        names,
        old: r.series.len() - todo.len(),
        ..Outcome::default()
    };

    let next = AtomicUsize::new(0);
    let wrong = AtomicUsize::new(0);
    // One core is left for the window.
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, 8)
        .min(todo.len().max(1));
    let (tx, rx) = mpsc::channel();
    let mut bad_condition = None;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let (tx, condition, show) = (tx.clone(), condition.clone(), show.clone());
            let (next, wrong, todo) = (&next, &wrong, &todo);
            scope.spawn(move || {
                while wrong.load(Ordering::Relaxed) == 0 && !stop() {
                    let Some(s) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let answer = load(store, s, &r.timeframe)
                        .map(|b| test(&s.instrument, &b, &condition, show.as_ref()));
                    if matches!(answer, Ok(Err(_))) {
                        wrong.store(1, Ordering::Relaxed);
                    }
                    if tx.send((*s, answer)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut done = 0;
        let mut told = Instant::now();
        for (s, answer) in rx {
            done += 1;
            match answer {
                Ok(Ok(Answer::Yes(m))) => {
                    out.tested += 1;
                    out.matches.push(Match {
                        id: s.id.clone(),
                        ..m
                    });
                }
                Ok(Ok(Answer::No)) => out.tested += 1,
                Ok(Ok(Answer::Unknown)) => out.unknown += 1,
                Ok(Err(e)) => bad_condition = Some(e),
                Err(e) => {
                    out.failed += 1;
                    out.error.get_or_insert(format!("{}: {e}", s.instrument));
                }
            }
            if told.elapsed() > Duration::from_millis(150) {
                told = Instant::now();
                progress(done, todo.len());
            }
        }
        out.stopped = done < todo.len();
    });
    if let Some(e) = bad_condition {
        return Err(e);
    }
    out.matches.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}
