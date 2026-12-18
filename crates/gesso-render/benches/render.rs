//! Criterion micro-benchmarks for page render, static publish, sitemap,
//! redirects and SEO metadata.

mod fixtures;

use criterion::{criterion_group, criterion_main, Criterion};
use fixtures::{
    count_nodes, large_page, medium_page, redirect_pairs, seo_page, site_100_pages, site_with,
    small_page,
};
use gesso_render::{
    render_page, render_redirect_html, render_redirect_rules, render_robots, render_sitemap,
    write_site, RenderOptions,
};
use std::hint::black_box;
use std::time::Duration;

fn criterion_config() -> Criterion {
    let mut c = Criterion::default();
    if std::env::var("GESSO_BENCH_QUICK").ok().as_deref() == Some("1") {
        c = c
            .sample_size(10)
            .warm_up_time(Duration::from_millis(200))
            .measurement_time(Duration::from_secs(1));
    }
    c
}

fn bench_pages(c: &mut Criterion) {
    let opts = RenderOptions::default();
    let cases = [
        ("render_page_small", small_page()),
        ("render_page_medium", medium_page()),
        ("render_page_500_nodes", large_page()),
    ];
    for (name, page) in cases {
        let n = count_nodes(&page.tree);
        let site = site_with(vec![page]);
        let label = format!("{name}_{n}_nodes");
        c.bench_function(&label, |b| {
            b.iter(|| {
                let rendered = render_page(
                    black_box(&site),
                    black_box(&site.pages[0]),
                    black_box(&opts),
                )
                .expect("bench page should render");
                black_box(rendered.html.len())
            });
        });
    }
}

fn bench_seo(c: &mut Criterion) {
    let site = site_with(vec![seo_page()]);
    let opts = RenderOptions::default();
    c.bench_function("render_seo_metadata", |b| {
        b.iter(|| {
            let rendered = render_page(
                black_box(&site),
                black_box(&site.pages[0]),
                black_box(&opts),
            )
            .expect("seo page should render");
            black_box(rendered.html.len())
        });
    });
}

fn bench_sitemap_redirects(c: &mut Criterion) {
    let site = site_100_pages();
    c.bench_function("render_sitemap_100_pages", |b| {
        b.iter(|| black_box(render_sitemap(black_box(&site)).len()));
    });
    c.bench_function("render_robots", |b| {
        b.iter(|| black_box(render_robots(black_box(&site)).len()));
    });
    let pairs = redirect_pairs(100);
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(s, t)| (s.as_str(), t.as_str()))
        .collect();
    c.bench_function("render_redirect_rules_100", |b| {
        b.iter(|| black_box(render_redirect_rules(black_box(refs.iter().copied())).len()));
    });
    c.bench_function("render_redirect_html", |b| {
        b.iter(|| black_box(render_redirect_html(black_box("/about/")).len()));
    });
}

fn bench_publish(c: &mut Criterion) {
    let site = site_100_pages();
    let opts = RenderOptions::default();
    let dir = tempfile::tempdir().expect("tempdir");
    c.bench_function("write_site_100_pages", |b| {
        b.iter(|| {
            let report = write_site(black_box(&site), black_box(dir.path()), black_box(&opts))
                .expect("100-page site should publish");
            black_box(report.files.len())
        });
    });
}

criterion_group! {
    name = benches;
    config = criterion_config();
    targets = bench_pages, bench_seo, bench_sitemap_redirects, bench_publish
}
criterion_main!(benches);
