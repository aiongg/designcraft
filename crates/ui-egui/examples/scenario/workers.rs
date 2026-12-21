//! `--jobs N`: the scenarios run in N worker processes of this program. Each process starts a
//! fresh app per scenario, as a single run does, and restores the process-wide colour settings
//! between scenarios; each scenario has a work folder of its own (`workdir.rs`). So a scenario
//! sees the same state whichever worker runs it, and in whatever order.
//!
//! Scenarios go to idle workers one at a time, the longest (most steps, setups included) first.
//! A worker that dies fails the scenario it was running, and a new worker takes its place.

use crate::format::{Scenario, Setups};
use crate::run::Outcome;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;

/// Marks a worker's result lines on its stdout; other lines are the app's and go to stderr.
const RESULT: &str = "@@scenario ";

/// Memory a worker may use at its peak (a 1440×900 window at 2× on a software renderer, plus the
/// largest scenario documents), for `--jobs auto`.
const WORKER_GB: f64 = 1.5;
/// Memory left free for everything else on the machine, for `--jobs auto`.
const KEEP_FREE_GB: f64 = 20.0;

#[derive(serde::Serialize, serde::Deserialize)]
struct Done {
    id: String,
    secs: f32,
    outcome: Outcome,
}

/// The worker count for `--jobs auto`: the cores but two, and no more than the memory above
/// `KEEP_FREE_GB` holds.
pub fn auto_jobs() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let by_cores = cores.saturating_sub(2).max(1);
    let by_memory = available_gb().map_or(by_cores, |gb| ((gb - KEEP_FREE_GB) / WORKER_GB).floor().max(1.0) as usize);
    by_cores.min(by_memory)
}

/// `MemAvailable` from /proc/meminfo, in GB.
fn available_gb() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0 / 1024.0)
}

/// Steps a scenario runs, setups expanded: the size estimate scenarios are handed out by.
fn weight(steps: &[Value], setups: &Setups, depth: usize) -> usize {
    steps
        .iter()
        .map(|step| match step.get("use").and_then(Value::as_str).and_then(|n| setups.get(n)) {
            Some(list) if depth < 16 => weight(list, setups, depth + 1),
            _ => 1,
        })
        .sum()
}

enum Event {
    Result(usize, Done),
    Exited(usize),
}

struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    /// The scenario it runs.
    running: Option<usize>,
}

fn spawn(slot: usize, paths: &[PathBuf], out: &Path, tx: &mpsc::Sender<Event>) -> Result<Worker, String> {
    let exe = std::env::current_exe().map_err(|e| format!("this program's path: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(paths).arg("--out").arg(out).arg("--worker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // llvmpipe starts a thread per core in every worker; screenshots are the only renders.
    if std::env::var_os("LP_NUM_THREADS").is_none() {
        cmd.env("LP_NUM_THREADS", "2");
    }
    let mut child = cmd.spawn().map_err(|e| format!("starting a worker: {e}"))?;
    let stdout = child.stdout.take().ok_or("a worker without stdout")?;
    let stdin = child.stdin.take();
    let tx = tx.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            match line.strip_prefix(RESULT) {
                Some(json) => match serde_json::from_str::<Done>(json) {
                    Ok(d) => {
                        let _ = tx.send(Event::Result(slot, d));
                    }
                    Err(e) => eprintln!("worker {slot}: unreadable result ({e})"),
                },
                None => eprintln!("{line}"),
            }
        }
        let _ = tx.send(Event::Exited(slot));
    });
    Ok(Worker { child, stdin, running: None })
}

/// Hands `w` the next scenario, or closes its stdin (which ends it) when none is left.
fn next(w: &mut Worker, queue: &mut VecDeque<usize>, scenarios: &[Scenario]) {
    w.running = None;
    while let Some(i) = queue.pop_front() {
        let sent = w.stdin.as_mut().is_some_and(|s| writeln!(s, "{}", scenarios[i].id).and_then(|()| s.flush()).is_ok());
        if sent {
            w.running = Some(i);
            return;
        }
        // A worker that can't be written to is ending: its exit hands the scenario on.
        queue.push_front(i);
        return;
    }
    w.stdin = None;
}

/// Runs every scenario in `jobs` workers and returns each one's outcome, in `scenarios` order.
/// `report` is called with each result as it arrives.
pub fn run_all(
    jobs: usize,
    paths: &[PathBuf],
    out: &Path,
    scenarios: &[Scenario],
    setups: &Setups,
    mut report: impl FnMut(&Scenario, &Outcome, f32),
) -> Result<Vec<Outcome>, String> {
    let mut order: Vec<usize> = (0..scenarios.len()).collect();
    let weights: Vec<usize> = scenarios
        .iter()
        .map(|s| {
            if s.not_scriptable.is_some() {
                return 0;
            }
            let setup = s.setup.as_ref().and_then(|n| setups.get(n)).map_or(0, |list| weight(list, setups, 1));
            setup + weight(&s.steps, setups, 0)
        })
        .collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(weights[i]), i));
    let mut queue: VecDeque<usize> = order.into();
    let mut results: Vec<Option<Outcome>> = scenarios.iter().map(|_| None).collect();
    let (tx, rx) = mpsc::channel();
    let mut workers: Vec<Option<Worker>> = Vec::new();
    for slot in 0..jobs.min(queue.len()).max(1) {
        let mut w = spawn(slot, paths, out, &tx)?;
        next(&mut w, &mut queue, scenarios);
        workers.push(Some(w));
    }
    let mut live = workers.len();
    while live > 0 {
        let Ok(ev) = rx.recv() else { break };
        match ev {
            Event::Result(slot, d) => {
                let Some(i) = scenarios.iter().position(|s| s.id == d.id) else { continue };
                report(&scenarios[i], &d.outcome, d.secs);
                results[i] = Some(d.outcome);
                if let Some(w) = workers[slot].as_mut() {
                    next(w, &mut queue, scenarios);
                }
            }
            Event::Exited(slot) => {
                live -= 1;
                let Some(mut w) = workers[slot].take() else { continue };
                let status = w.child.wait().map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
                if let Some(i) = w.running.filter(|&i| results[i].is_none()) {
                    let o = Outcome::panicked(format!("the worker process ended ({status})"));
                    report(&scenarios[i], &o, 0.0);
                    results[i] = Some(o);
                }
                if !queue.is_empty() {
                    let mut nw = spawn(slot, paths, out, &tx)?;
                    next(&mut nw, &mut queue, scenarios);
                    workers[slot] = Some(nw);
                    live += 1;
                }
            }
        }
    }
    Ok(results.into_iter().map(|r| r.unwrap_or_else(|| Outcome::panicked("no result came back from the workers".into()))).collect())
}

/// The worker side: reads scenario ids from stdin, one per line, runs each with `run_one`, and
/// writes the results to stdout.
pub fn serve(scenarios: &[Scenario], mut run_one: impl FnMut(&Scenario) -> (Outcome, f32)) {
    let mut stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let id = line.trim();
        let (outcome, secs) = match scenarios.iter().find(|s| s.id == id) {
            Some(s) => run_one(s),
            None => (Outcome::panicked(format!("the worker has no scenario {id}")), 0.0),
        };
        let done = Done { id: id.to_string(), secs, outcome };
        let _ = writeln!(stdout, "{RESULT}{}", serde_json::to_string(&done).unwrap_or_default());
        let _ = stdout.flush();
    }
}
