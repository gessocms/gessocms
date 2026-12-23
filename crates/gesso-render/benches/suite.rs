//! Custom render suite: real p50/p95/p99, JSON/Markdown, CI budgets.
//!
//!     cargo bench -p gesso-render --bench suite -- --mode ci --json-out /tmp/render.json

mod fixtures;
mod stats;

use fixtures::{
    count_nodes, large_page, medium_page, redirect_pairs, seo_page, site_100_pages, site_with,
    small_page,
};
use gesso_render::{
    render_page, render_redirect_html, render_redirect_rules, render_robots, render_sitemap,
    RenderOptions,
};
use serde_json::json;
use stats::{failed, json_out_path, markdown_table, measurement_json, sample, write_json, Mode};
use std::hint::black_box;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = Mode::parse(&args);
    let opts = RenderOptions::default();

    let small = small_page();
    let medium = medium_page();
    let large = large_page();
    assert!(
        (500..600).contains(&count_nodes(&large.tree)),
        "large page should be ~500 nodes, got {}",
        count_nodes(&large.tree)
    );

    let mut rows = Vec::new();

    for (name, page, budget) in [
        ("render_page_small", small, Some(2_000_000)),
        ("render_page_medium", medium, Some(5_000_000)),
        ("render_page_500_nodes", large, Some(15_000_000)),
        ("render_seo_metadata", seo_page(), Some(5_000_000)),
    ] {
        let site = site_with(vec![page]);
        rows.push(sample(name, mode, budget, || {
            let rendered = render_page(&site, &site.pages[0], &opts).expect("render");
            black_box(rendered.html.len());
        }));
    }

    let site100 = site_100_pages();
    rows.push(sample(
        "render_sitemap_100_pages",
        mode,
        Some(2_000_000),
        || {
            black_box(render_sitemap(&site100).len());
        },
    ));
    rows.push(sample("render_robots", mode, Some(500_000), || {
        black_box(render_robots(&site100).len());
    }));

    let pairs = redirect_pairs(100);
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(s, t)| (s.as_str(), t.as_str()))
        .collect();
    rows.push(sample(
        "render_redirect_rules_100",
        mode,
        Some(1_000_000),
        || {
            black_box(render_redirect_rules(refs.iter().copied()).len());
        },
    ));
    rows.push(sample("render_redirect_html", mode, Some(500_000), || {
        black_box(render_redirect_html("/about/").len());
    }));

    // Writing them is part of `gesso-server`, see its `publish` suite.
    rows.push(sample("render_100_pages", mode, Some(10_000_000), || {
        for page in &site100.pages {
            let rendered = render_page(&site100, page, &opts).expect("render");
            black_box(rendered.html.len());
        }
    }));

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let report = json!({
        "suite": "gesso-render",
        "mode": mode.name,
        "generated_at_unix": now,
        "measurements": rows.iter().map(measurement_json).collect::<Vec<_>>(),
    });

    print!("{}", markdown_table("Render", &rows));
    if let Some(path) = json_out_path(&args) {
        write_json(&path, &report).expect("write json");
        eprintln!("wrote {path}");
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }

    let bad = failed(&rows);
    if !bad.is_empty() {
        eprintln!("render suite exceeded p99 budget: {}", bad.join(", "));
        std::process::exit(1);
    }
}
