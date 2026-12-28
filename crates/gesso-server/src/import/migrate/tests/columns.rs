//! Columns of a spreadsheet: what a person sees and can decide about them.

use super::super::reading;
use super::plan::site;
use super::*;
use serde_json::json;

const SIMPLE: &str = "title,date,price,path,body
Oak stool,2023-05-04,\"49,50\",/shop/oak/,A stool.
Ash bench,2023-08-19,\"1.120,00\",/shop/ash/,A bench.
Pine shelf,soon,ask us,/shop/pine/,A shelf.
";

fn simple() -> ImportBundle {
    bundle("simple.csv", SIMPLE.as_bytes())
}

fn with(choices: serde_json::Value) -> Choices {
    serde_json::from_value(choices).unwrap()
}

fn field<'a>(plan: &'a ImportPlan, key: &str) -> &'a FieldMapping {
    let mut all = plan.collections[0].fields.iter();
    all.find(|f| f.source == key).unwrap()
}

fn days(b: &ImportBundle, p: &ImportPlan) -> Vec<Option<String>> {
    let (from, to) = (&b.collections[0], &p.collections[0]);
    let day = |i| to.dates(from, i, i64::MAX).published.map(dates::iso_day);
    from.items.iter().map(day).collect()
}

#[test]
fn a_date_column_is_shown_as_the_day_of_publication() {
    let b = simple();
    let p = plan(&b, &SiteSnapshot::default());
    let date = field(&p, "date");
    assert_eq!(date.target, FieldTarget::Published);
    assert_eq!((date.filled, date.misfits), (2, 0));
    let iso = |d: &str| Some(d.to_owned());
    let old = [iso("2023-05-04"), iso("2023-08-19"), None];
    assert_eq!(days(&b, &p), old);
    // What cannot be read is not lost in silence.
    assert_eq!(note_lines(&b), ["Field/date ×1"]);

    // It can be a field like any other, and then it is no day of publication.
    for (choice, target) in [
        (json!("skip"), FieldTarget::Skip),
        (
            json!("new"),
            FieldTarget::New {
                key: "date".into(),
                kind: FieldKind::DateTime,
            },
        ),
    ] {
        let choices = with(json!({ "fields": { "simple": { "date": choice } } }));
        let p = plan_with(&b, &SiteSnapshot::default(), &choices);
        assert_eq!(field(&p, "date").target, target);
        assert_eq!(days(&b, &p), [None, None, None]);
    }
}

/// `date` of a list of events is when they take place.
#[test]
fn a_day_to_come_is_no_day_of_publication() {
    let csv = "title,date\nOpen day,2024-05-01\nMarket,2024-12-08\n";
    let b = bundle("events.csv", csv.as_bytes());
    let at = |day: &str| SiteSnapshot {
        at: dates::millis(day).unwrap(),
        ..SiteSnapshot::default()
    };
    let kind = FieldKind::Date;
    let new = FieldTarget::New {
        key: "date".into(),
        kind,
    };
    let p = plan(&b, &at("2024-06-01"));
    assert_eq!(field(&p, "date").target, new);
    let p = plan(&b, &at("2025-01-01"));
    assert_eq!(field(&p, "date").target, FieldTarget::Published);
    // The site may have a field for it.
    let mut own = at("2025-01-01");
    own.collections.push(SiteCollection {
        key: "events".into(),
        name: "Events".into(),
        fields: vec![SiteField {
            key: "date".into(),
            name: "Date".into(),
            kind: Some(FieldKind::DateTime),
            target: None,
            required: false,
        }],
        ..SiteCollection::default()
    });
    let target = FieldTarget::Existing {
        key: "date".into(),
        kind: FieldKind::DateTime,
    };
    assert_eq!(field(&plan(&b, &own), "date").target, target);
}

#[test]
fn a_person_can_say_that_the_rows_were_public() {
    let b = simple();
    assert!(b.collections[0].is_silent);
    let p = plan(&b, &SiteSnapshot::default());
    assert_eq!((p.counts.published, p.counts.drafts), (0, 3));
    assert_eq!(p.redirects.len(), 0);
    let draft = |p: &ImportPlan| p.notes.iter().any(|n| n.name == "draft");
    assert!(draft(&p));

    let choices = with(json!({ "public": ["simple"] }));
    let p = plan_with(&b, &SiteSnapshot::default(), &choices);
    assert_eq!((p.counts.published, p.counts.drafts), (3, 0));
    let c = &p.collections[0];
    assert!(c.items.iter().all(|i| i.status == Status::Published));
    // So people know their addresses. Here they stay what they were.
    assert_eq!(c.items[0].address.as_deref(), Some("/shop/oak-stool/"));
    let old: Vec<&str> = p.redirects.iter().map(|r| r.from.as_str()).collect();
    assert_eq!(old, ["shop/ash", "shop/oak", "shop/pine"]);
    assert!(!draft(&p));

    // A file that says it is believed.
    for csv in [
        "title,status\nOne,published\nTwo,draft\n",
        "title,published\nOne,true\nTwo,false\n",
    ] {
        let b = bundle("simple.csv", csv.as_bytes());
        assert!(!b.collections[0].is_silent, "{csv}");
        let p = plan_with(&b, &SiteSnapshot::default(), &choices);
        assert_eq!((p.counts.published, p.counts.drafts), (1, 1), "{csv}");
        assert!(!draft(&p) && note_lines(&b).is_empty());
    }
}

#[test]
fn a_row_without_a_title_stays_a_draft_and_is_named() {
    let silent = "title,text\nOne,a\nTwo,b\n ,c\n";
    let told = "title,status\nOne,published\nTwo,published\n,published\n";
    let choices = with(json!({ "public": ["simple"] }));
    for csv in [silent, told] {
        let b = bundle("simple.csv", csv.as_bytes());
        let p = plan_with(&b, &SiteSnapshot::default(), &choices);
        assert_eq!((p.counts.published, p.counts.drafts), (2, 1), "{csv}");
        assert_eq!(p.collections[0].items[2].status, Status::Draft);
        let mut notes = p.notes.iter();
        let note = notes.find(|n| n.name == "untitled").expect("a note");
        assert_eq!((note.count, note.items.len()), (1, 1));
        assert_eq!(note.items[0].title, "Item line 4");
        assert!(p.notes.iter().all(|n| n.name != "draft"), "said once");
    }
}

#[test]
fn a_column_can_have_another_type() {
    let b = simple();
    let p = plan(&b, &SiteSnapshot::default());
    let price = field(&p, "price");
    assert_eq!(price.kind, FieldKind::Text);
    assert_eq!(price.kinds, reading::kinds(FieldKind::Text));
    // The parts every entry has are what they are.
    assert_eq!(field(&p, "title").kinds, [FieldKind::Text]);

    let choices = with(json!({ "kinds": { "simple": { "price": "number", "title": "date" } } }));
    let p = plan_with(&b, &SiteSnapshot::default(), &choices);
    let price = field(&p, "price");
    let new = FieldTarget::New {
        key: "price".into(),
        kind: FieldKind::Number,
    };
    assert_eq!((&price.target, price.misfits), (&new, 1));
    let read = |i: usize| {
        let raw = b.collections[0].items[i].value("price").unwrap();
        price.reading.read(raw, price.kind)
    };
    let number = |n: f64| Some(FieldValue::Number(serde_json::Number::from_f64(n).unwrap()));
    assert_eq!(
        (read(0), read(1), read(2)),
        (number(49.5), number(1120.0), None)
    );
    assert_eq!(field(&p, "title").kind, FieldKind::Text);
}

/// Text of the export goes into a field of the site when all of it fits.
#[test]
fn a_field_of_the_site_takes_what_reads_as_its_type() {
    let mut own = site();
    own.collections[0].fields.push(SiteField {
        key: "price".into(),
        name: "Price".into(),
        kind: Some(FieldKind::Number),
        target: None,
        required: false,
    });
    let to = FieldTarget::Existing {
        key: "price".into(),
        kind: FieldKind::Number,
    };
    for (last, fits) in [("7", true), ("ask us", false)] {
        let csv = format!("title,price\nOak,\"49,50\"\nAsh,{last}\n");
        let b = bundle("posts.csv", csv.as_bytes());
        let p = plan(&b, &own);
        assert_eq!(field(&p, "price").target == to, fits, "{last}");
        assert_eq!(field(&p, "price").options.contains(&"price".into()), fits);
    }
}

#[test]
fn a_collection_can_have_another_name() {
    let b = bundle("simple.csv", b"title,body\nOak,x\n");
    let c = &plan(&b, &SiteSnapshot::default()).collections[0];
    assert_eq!((&*c.name, &*c.singular), ("Simple", "Entry"));
    let choices = with(json!({ "names": { "simple": { "name": " Products ", "singular": "" } } }));
    let c = &plan_with(&b, &SiteSnapshot::default(), &choices).collections[0];
    assert_eq!((&*c.name, &*c.singular), ("Products", "Entry"));
    assert_eq!(c.target, CollectionTarget::New("products".into()));
    assert_eq!(c.route.as_deref(), Some("products"));
}

/// The posts of the old site may go into a collection that has a feed.
#[test]
fn the_old_feed_leads_to_the_feed_of_an_existing_collection() {
    let b = bundle("wordpress.xml", &fixture("wordpress.xml"));
    let mut own = site();
    own.collections[0].slugs.clear();
    let choices = with(json!({ "collections": { "posts": { "existing": "posts" } } }));
    assert_eq!(plan_with(&b, &own, &choices).feeds, []);
    own.collections[0].has_feed = true;
    let p = plan_with(&b, &own, &choices);
    assert_eq!(p.feeds[0].from, "feed");
    assert_eq!(p.feeds[0].to, "blog/feed.xml");
}
