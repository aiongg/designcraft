//! Area test harness: runs scenario files (one per acceptance id, `scenarios/README.md`) against
//! DesignCraft and writes a report with screenshots.
//!
//! `cargo run --release -p designcraft-ui-egui --example scenario -- scenarios/tables --out DIR [--only TBL-P05] [--jobs N|auto] [--live PORT]`
//!
//! In-process by default: each scenario gets a fresh app in an offscreen `egui_kittest` harness.
//! `--jobs N` runs them in N worker processes (`workers.rs`); `auto` sizes N to the cores and the
//! free memory. Each scenario's `$out` is a folder of its own, `--out`/<id> (`workdir.rs`).
//! `--check` only loads the files and lists each scenario's problems (unknown setup or action).
//! `--live PORT` drives a running `designcraft --control PORT` instead; it shares one window
//! across scenarios, and the observers the control protocol lacks report "not scriptable (live)".
//! Exits 1 when a scenario failed, 2 on a usage or file error.

mod driver;
mod exports;
mod files;
mod fixtures;
mod format;
mod inprocess;
mod native;
mod report;
mod run;
mod workdir;
mod workers;

use driver::Driver;
use std::path::PathBuf;

struct Args {
    paths: Vec<PathBuf>,
    out: PathBuf,
    only: Vec<String>,
    live: Option<u16>,
    check: bool,
    jobs: usize,
    /// Internal: a worker of a `--jobs` run, reading scenario ids from stdin.
    worker: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args { paths: vec![], out: PathBuf::from("scenario-report"), only: vec![], live: None, check: false, jobs: 1, worker: false };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--out" => a.out = it.next().ok_or("--out needs a folder")?.into(),
            "--only" => a.only.push(it.next().ok_or("--only needs an id or prefix")?),
            "--live" => a.live = Some(it.next().and_then(|p| p.parse().ok()).ok_or("--live needs a port")?),
            "--check" => a.check = true,
            "--jobs" => {
                a.jobs = match it.next().as_deref() {
                    Some("auto") => workers::auto_jobs(),
                    Some(n) => n.parse().ok().filter(|&n| n > 0).ok_or("--jobs needs a count above 0 or auto")?,
                    None => return Err("--jobs needs a count or auto".into()),
                }
            }
            "--worker" => a.worker = true,
            "-h" | "--help" => return Err(String::new()),
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            p => a.paths.push(p.into()),
        }
    }
    if a.paths.is_empty() {
        return Err("give a scenario folder or files".into());
    }
    if a.live.is_some() && a.jobs > 1 {
        return Err("--live drives one window: it takes no --jobs".into());
    }
    Ok(a)
}

fn git(args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git").args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("usage: scenario <scenario dir or files…> --out DIR [--only ID-PREFIX]… [--jobs N|auto] [--live PORT] [--check]");
            std::process::exit(2);
        }
    };
    let (mut scenarios, setups) = match format::load(&a.paths) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if !a.only.is_empty() {
        scenarios.retain(|s| a.only.iter().any(|o| s.id.starts_with(o.as_str())));
        if let Some(o) = a.only.iter().find(|o| !scenarios.iter().any(|s| s.id.starts_with(o.as_str()))) {
            eprintln!("--only {o} matches no scenario");
            std::process::exit(2);
        }
    }
    if scenarios.is_empty() {
        eprintln!("no scenarios found");
        std::process::exit(2);
    }
    if a.check {
        // Load-check only: every file parsed above; list each scenario with its problems.
        let mut bad = 0;
        for s in &scenarios {
            let problems = run::check(s, &setups);
            let state = if s.not_scriptable.is_some() {
                "not scriptable"
            } else if problems.is_empty() {
                "ok"
            } else {
                "problems"
            };
            println!("{} {state}", s.id);
            for p in &problems {
                println!("  {p}");
            }
            bad += usize::from(!problems.is_empty());
        }
        println!("{} scenarios, {} setups, {bad} with problems", scenarios.len(), setups.len());
        std::process::exit(if bad > 0 { 1 } else { 0 });
    }
    if let Err(e) = std::fs::create_dir_all(a.out.join("shots")) {
        eprintln!("{}: {e}", a.out.display());
        std::process::exit(2);
    }
    if a.worker {
        let mut colour_settings = None;
        workers::serve(&scenarios, |sc| {
            let (o, secs, _) = run_one(None, sc, &setups, &a.out, &mut colour_settings);
            (o, secs)
        });
        return;
    }
    let mut live = match a.live {
        Some(port) => match driver::Live::connect(port) {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    let print = |s: &format::Scenario, o: &run::Outcome, secs: f32| {
        let detail = o.failure.as_ref().map(|f| format!(" ({}: expected {}; got {})", f.at, f.expected, f.actual)).unwrap_or_default();
        println!("{} {}{} [{:.1}s]", s.id, o.status.label(), detail, secs);
    };
    let mut entries = Vec::new();
    let mut driver_name = "in-process";
    if a.jobs > 1 {
        let started = std::time::Instant::now();
        println!("{} workers", a.jobs);
        match workers::run_all(a.jobs, &a.paths, &a.out, &scenarios, &setups, print) {
            Ok(outcomes) => entries.extend(scenarios.iter().zip(outcomes).map(|(s, o)| report::Entry { s, o })),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
        println!("all scenarios in {:.1}s", started.elapsed().as_secs_f32());
    } else {
        let mut colour_settings = None;
        for s in &scenarios {
            let (o, secs, name) = run_one(live.as_mut(), s, &setups, &a.out, &mut colour_settings);
            driver_name = name;
            print(s, &o, secs);
            entries.push(report::Entry { s, o });
        }
    }
    let commit = git(&["log", "-1", "--format=%h (%cs)"]).unwrap_or_else(|| "unknown".into());
    let meta = report::Meta { driver: driver_name, commit: &commit };
    if let Err(e) = report::write(&a.out, &entries, &meta) {
        eprintln!("writing the report: {e}");
        std::process::exit(2);
    }
    println!("{}", report::summary(&entries));
    println!("report: {}", a.out.join("index.html").display());
    if entries.iter().any(|e| e.o.status == run::Status::Failed) {
        std::process::exit(1);
    }
}

/// Runs one scenario: on the live window, or on a fresh in-process app. Returns its outcome, the
/// seconds it took and the driver's name.
fn run_one(
    live: Option<&mut driver::Live>,
    s: &format::Scenario,
    setups: &format::Setups,
    out: &std::path::Path,
    colour_settings: &mut Option<serde_json::Value>,
) -> (run::Outcome, f32, &'static str) {
    let started = std::time::Instant::now();
    let mut fresh;
    let d: &mut dyn Driver = match live {
        Some(l) => l,
        None => {
            fresh = inprocess::InProcess::new(1440.0, 900.0);
            &mut fresh
        }
    };
    if s.not_scriptable.is_none()
        && let Err(e) = run::restore_process_state(d, colour_settings)
    {
        eprintln!("{}: the colour settings could not be reset: {e}", s.id);
    }
    let work = match workdir::prepare(out, &s.id) {
        Ok(w) => w,
        Err(e) => return (run::Outcome::panicked(format!("the scenario's work folder: {e}")), 0.0, d.name()),
    };
    // A panic in the app under test fails that scenario; the others still run and report.
    let mut o = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run::run(d, s, setups, &work))).unwrap_or_else(|p| {
        let msg = p.downcast_ref::<&str>().map(|m| m.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        run::Outcome::panicked(msg)
    });
    if let Err(e) = workdir::collect(&work, out) {
        o.notes.push(format!("moving the screenshots out of the scenario's folder: {e}"));
    }
    (o, started.elapsed().as_secs_f32(), d.name())
}
