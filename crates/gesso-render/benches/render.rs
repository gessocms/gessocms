//! Render throughput for a ~550-node page with repeated styles.

use criterion::{criterion_group, criterion_main, Criterion};
use gesso_render::{
    render_page, RenderNode, RenderNodeKind, RenderOptions, RenderPage, RenderSite,
};
use std::hint::black_box;

fn big_page() -> RenderSite {
    let mut children = Vec::with_capacity(50);
    for i in 0..50 {
        let mut section = RenderNode::new(format!("s{i}"), RenderNodeKind::Section)
            .with_style_prop("display", "flex")
            .with_style_prop("flex-direction", "column")
            .with_style_prop("gap", "16px")
            .with_style_prop("padding", "24px");
        for j in 0..10 {
            section = section.with_child(
                RenderNode::new(format!("h{i}-{j}"), RenderNodeKind::Heading)
                    .with_text(format!("Heading {i}-{j}"))
                    .with_level(2)
                    .with_style_prop("font-size", "24px")
                    .with_style_prop("color", "#111111"),
            );
        }
        children.push(section);
    }
    let page = RenderPage::new(
        "p1",
        "",
        "Bench",
        RenderNode::new("root", RenderNodeKind::Container).with_children(children),
    );
    RenderSite::single(page)
}

fn bench_render(c: &mut Criterion) {
    let site = big_page();
    let opts = RenderOptions::default();
    c.bench_function("render_page_550_nodes", |b| {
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

criterion_group!(benches, bench_render);
criterion_main!(benches);
