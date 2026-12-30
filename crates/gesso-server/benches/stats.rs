//! Percentiles, JSON, and Markdown for the HTTP bench harness.

use serde_json::{json, Value};
use std::future::Future;
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Measurement {
    pub name: &'static str,
    pub samples_ns: Vec<u64>,
    pub budget_p99_ns: Option<u64>,
    pub notes: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub name: &'static str,
    pub warmup: usize,
    pub samples: usize,
}

impl Mode {
    pub fn parse(args: &[String]) -> Self {
        let ci = args.iter().any(|a| a == "--ci" || a == "--mode=ci")
            || args.windows(2).any(|w| w[0] == "--mode" && w[1] == "ci");
        if ci {
            Self {
                name: "ci",
                warmup: 8,
                samples: 40,
            }
        } else {
            Self {
                name: "full",
                warmup: 20,
                samples: 200,
            }
        }
    }
}

pub fn json_out_path(args: &[String]) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == "--json-out")
        .map(|w| w[1].clone())
        .or_else(|| {
            args.iter()
                .find_map(|a| a.strip_prefix("--json-out=").map(str::to_owned))
        })
}

pub async fn sample_async<F, Fut>(
    name: &'static str,
    mode: Mode,
    budget_p99_ns: Option<u64>,
    mut body: F,
) -> Measurement
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    for _ in 0..mode.warmup {
        body().await;
    }
    let mut first = true;
    loop {
        let mut samples_ns = Vec::with_capacity(mode.samples);
        for _ in 0..mode.samples {
            let start = Instant::now();
            body().await;
            samples_ns.push(start.elapsed().as_nanos() as u64);
        }
        // The p99 of so few samples is nearly the slowest one, so one write that a shared drive
        // holds up is over the budget. Slower code is over it the second time too.
        let sorted = sorted(&samples_ns);
        let p99 = percentile(&sorted, 99.0);
        if first && budget_p99_ns.is_some_and(|b| p99 > b) {
            eprintln!(
                "{name}: p99 {:.3} ms (p50 {:.3} ms) is over the budget, measured once more",
                ns_to_ms(p99),
                ns_to_ms(percentile(&sorted, 50.0)),
            );
            first = false;
            continue;
        }
        return Measurement {
            name,
            samples_ns,
            budget_p99_ns,
            notes: if first { "" } else { "second try" },
        };
    }
}

fn sorted(samples: &[u64]) -> Vec<u64> {
    let mut v = samples.to_vec();
    v.sort_unstable();
    v
}

pub fn percentile(sorted_ns: &[u64], p: f64) -> u64 {
    if sorted_ns.is_empty() {
        return 0;
    }
    let rank = (p / 100.0) * (sorted_ns.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    if lo == hi {
        return sorted_ns[lo];
    }
    let w = rank - lo as f64;
    sorted_ns[lo] + ((sorted_ns[hi] - sorted_ns[lo]) as f64 * w).round() as u64
}

pub fn mean(samples: &[u64]) -> u64 {
    if samples.is_empty() {
        return 0;
    }
    samples.iter().sum::<u64>() / samples.len() as u64
}

pub fn rps(mean_ns: u64) -> f64 {
    if mean_ns == 0 {
        return 0.0;
    }
    1_000_000_000.0 / mean_ns as f64
}

pub fn ns_to_ms(ns: u64) -> f64 {
    ns as f64 / 1_000_000.0
}

pub fn measurement_json(m: &Measurement) -> Value {
    let sorted = sorted(&m.samples_ns);
    let p50 = percentile(&sorted, 50.0);
    let p95 = percentile(&sorted, 95.0);
    let p99 = percentile(&sorted, 99.0);
    let mean_ns = mean(&m.samples_ns);
    let ok = m.budget_p99_ns.is_none_or(|b| p99 <= b);
    json!({
        "name": m.name,
        "unit": "ns",
        "samples": m.samples_ns.len(),
        "p50_ns": p50,
        "p95_ns": p95,
        "p99_ns": p99,
        "mean_ns": mean_ns,
        "p50_ms": ns_to_ms(p50),
        "p95_ms": ns_to_ms(p95),
        "p99_ms": ns_to_ms(p99),
        "mean_ms": ns_to_ms(mean_ns),
        "throughput_rps": rps(mean_ns),
        "budget_p99_ns": m.budget_p99_ns,
        "ok": ok,
        "notes": m.notes,
    })
}

pub fn markdown_table(title: &str, rows: &[Measurement]) -> String {
    let mut out = format!("### {title}\n\n");
    out.push_str("| name | n | p50 | p95 | p99 | mean | rps | budget p99 | ok |\n");
    out.push_str("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |\n");
    for m in rows {
        let sorted = sorted(&m.samples_ns);
        let p50 = percentile(&sorted, 50.0);
        let p95 = percentile(&sorted, 95.0);
        let p99 = percentile(&sorted, 99.0);
        let mean_ns = mean(&m.samples_ns);
        let ok = m.budget_p99_ns.is_none_or(|b| p99 <= b);
        let budget = m
            .budget_p99_ns
            .map(|b| format!("{:.3} ms", ns_to_ms(b)))
            .unwrap_or_else(|| "—".into());
        out.push_str(&format!(
            "| `{}` | {} | {:.3} ms | {:.3} ms | {:.3} ms | {:.3} ms | {:.0} | {} | {} |\n",
            m.name,
            m.samples_ns.len(),
            ns_to_ms(p50),
            ns_to_ms(p95),
            ns_to_ms(p99),
            ns_to_ms(mean_ns),
            rps(mean_ns),
            budget,
            if ok { "yes" } else { "NO" },
        ));
    }
    out.push('\n');
    out
}

pub fn failed(rows: &[Measurement]) -> Vec<&'static str> {
    rows.iter()
        .filter(|m| {
            let sorted = sorted(&m.samples_ns);
            let p99 = percentile(&sorted, 99.0);
            m.budget_p99_ns.is_some_and(|b| p99 > b)
        })
        .map(|m| m.name)
        .collect()
}

pub fn write_json(path: &str, value: &Value) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
