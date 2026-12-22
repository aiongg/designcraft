//! `file.printSummary` describes the job `file.print` sends.

use designcraft_engine::Session;
use serde_json::{Value, json};

fn value(summary: &Value, group: &str, key: &str) -> String {
    let groups = summary["groups"].as_array().unwrap();
    let group = groups.iter().find(|g| g["id"] == group).unwrap_or_else(|| panic!("no group {group}: {summary}"));
    let line = group["lines"].as_array().unwrap().iter().find(|l| l["key"] == key).unwrap_or_else(|| panic!("no line {key}: {summary}"));
    line["value"].as_str().unwrap().to_owned()
}

/// The summary's printer, copies and page count are the dry run's for every range, sequence and layout choice, and what
/// one refuses the other refuses with the same words.
#[test]
fn the_summary_and_the_dry_run_agree() {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 6, "facingPages": true})).unwrap();
    s.execute("layout.createAlternate", &json!({"name": "Wide", "width": 900, "height": 600})).unwrap();
    let pages =
        [json!({}), json!({"pages": "2-4"}), json!({"pages": [5, 1]}), json!({"layouts": ["Wide"]}), json!({"layouts": [], "separateJobs": true})];
    let mut refused = 0;
    for base in pages.into_iter().chain([json!({"pages": "99"}), json!({"layouts": ["Nope"]}), json!({"duplex": "sideways"})]) {
        for (spreads, sequence) in [(false, "all"), (false, "odd"), (false, "even"), (true, "all"), (true, "odd")] {
            let mut p = base.clone();
            for (key, v) in [("printer", json!("Office")), ("copies", json!(3)), ("spreads", json!(spreads)), ("sequence", json!(sequence))] {
                p[key] = v;
            }
            let summary = s.execute("file.printSummary", &p);
            p["dryRun"] = json!(true);
            match (summary, s.execute("file.print", &p)) {
                (Ok(summary), Ok(job)) => {
                    let count = value(&summary, "general", "pages");
                    assert_eq!(count.split(' ').next().unwrap(), job["pages"].to_string(), "{p}");
                    assert_eq!(value(&summary, "printer", "printer"), job["printer"].as_str().unwrap());
                    assert_eq!(value(&summary, "printer", "copies"), job["copies"].to_string());
                }
                (Err(summary), Err(job)) => {
                    refused += 1;
                    assert_eq!(summary.to_string(), job.to_string(), "{p}");
                }
                (summary, job) => panic!("{p}: the summary says {summary:?}, the job {job:?}"),
            }
        }
    }
    assert!(refused > 0);
}
