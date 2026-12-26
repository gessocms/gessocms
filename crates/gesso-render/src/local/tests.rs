use super::*;
use crate::model::Picked;

fn place(all: &[(&str, FieldValue)]) -> CollectionItem {
    CollectionItem {
        id: "A".into(),
        slug: "austin".into(),
        title: "Hill Street".into(),
        url: Some("/locations/austin/".into()),
        data: all
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        ..CollectionItem::default()
    }
}

fn line(all: &[(&str, &str)]) -> BTreeMap<String, FieldValue> {
    let value = |k: &str, v: &str| match k {
        "day" => FieldValue::Choices(vec![Picked {
            value: v.into(),
            label: v.into(),
        }]),
        _ => FieldValue::Text(v.into()),
    };
    all.iter()
        .map(|(k, v)| ((*k).to_owned(), value(k, v)))
        .collect()
}

fn week(days: &[(&str, &str, &str)]) -> FieldValue {
    let days = days.iter();
    FieldValue::Rows(
        days.map(|(day, opens, closes)| {
            line(&[("day", day), ("opens", opens), ("closes", closes)])
        })
        .collect(),
    )
}

fn no_picture(src: &str) -> ImageAsset {
    ImageAsset::new(src, "")
}

#[test]
fn every_language_has_every_word_and_the_blocks_can_be_read() {
    assert_eq!(local_words("de-AT").closed, "Geschlossen");
    assert_eq!(local_words("xx").days[0], "Monday");
    let names: Vec<_> = own_blocks().iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, [HOURS, CONTACT, MAP, PRICES, FINDER]);
}

#[test]
fn days_with_the_same_hours_share_a_line() {
    let open = week(&[
        ("mon", "09:00", "17:30"),
        ("tue", "09:00", "17:30"),
        ("wed", "09:00", "12:00"),
        ("wed", "13:00", "17:00"),
        ("sat", "10:00", "14:00"),
    ]);
    let hours = hours_of(&place(&[("hours", open)]));
    let lines = about::week(&hours, "en");
    let lines: Vec<_> = lines.iter().map(|(d, h)| format!("{d}: {h}")).collect();
    assert_eq!(
        lines,
        [
            "Monday – Tuesday: 9 am – 5:30 pm",
            "Wednesday: 9 am – 12 pm, 1 pm – 5 pm",
            "Thursday – Friday: Closed",
            "Saturday: 10 am – 2 pm",
            "Sunday: Closed"
        ]
    );
    assert_eq!(clock("17:30", "pt-BR"), "17:30");
}

#[test]
fn days_that_are_over_are_left_out() {
    let other = FieldValue::Rows(vec![
        line(&[("from", "2027-01-01")]),
        line(&[
            ("from", "2027-12-24"),
            ("until", "2027-12-26"),
            ("note", "Holidays"),
        ]),
        line(&[
            ("from", "2027-12-31"),
            ("opens", "10:00"),
            ("closes", "13:00"),
        ]),
    ]);
    let shop = place(&[
        ("special_hours", other),
        ("town", FieldValue::Text("Austin".into())),
    ]);
    let shown = given(HOURS, &shop, &Vec::new, "en", "2027-12-25").unwrap();
    let text = serde_json::to_string(&shown.fields).unwrap();
    assert!(!text.contains("January") && text.contains("Closed") && text.contains("10 am – 1 pm"));
    let about = about(&shop, &[], "2027-12-25");
    assert_eq!(
        about["specialOpeningHoursSpecification"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(about["address"]["addressLocality"], "Austin");
    assert!(given(MAP, &shop, &Vec::new, "en", "").is_none());
}

fn text(id: &str, text: &str) -> RenderNode {
    let mut node = RenderNode::new(id, RenderNodeKind::Text);
    node.text = Some(text.into());
    node
}

fn rule(at: Option<Where>, open: Option<Open>) -> Option<Box<LocalRule>> {
    Some(Box::new(LocalRule { at, open }))
}

#[test]
fn a_page_has_what_is_for_its_location_and_what_that_added() {
    let mut free = text("free", "Welcome");
    free.local = rule(None, Some(Open::Free));
    let mut only = text("only", "For Boston");
    only.local = rule(Some(Where::only("B")), None);
    let mut spot = RenderNode::new("spot", RenderNodeKind::Section);
    spot.local = rule(None, Some(Open::Place));
    let mut root = RenderNode::new("root", RenderNodeKind::Section);
    root.children = vec![free, only, text("fixed", "Same"), spot];
    let parts = json!({
        "own": { "free": { "text": "Hi <b>" }, "fixed": { "text": "No" } },
        "added": [
            { "id": "a", "at": "spot", "kind": "notice", "title": "Closed on Monday" },
            { "id": "b", "at": "gone", "title": "Nowhere" },
        ],
    });
    let data = json!({ "parts": parts });
    let parts = Parts::of(data.as_object().unwrap());
    let page = |id: &str, parts: Option<&Parts>| {
        let spot = Spot {
            id: id.into(),
            groups: Vec::new(),
        };
        let visit = Visit {
            spot: Some(&spot),
            parts,
            shared: &[],
            picture: &no_picture,
            given: &|_| None,
        };
        let page = fit(root.clone(), &visit).unwrap();
        serde_json::to_string(&page).unwrap()
    };
    let austin = page("A", Some(&parts));
    assert!(
        austin.contains("Hi <b>") && austin.contains("Same") && austin.contains("Closed on Monday")
    );
    assert!(
        !austin.contains("Boston") && !austin.contains("Nowhere") && !austin.contains("\"local\"")
    );
    let boston = page("B", None);
    assert!(
        boston.contains("For Boston") && boston.contains("Welcome") && !boston.contains("spot")
    );
}

#[test]
fn what_a_location_adds_lines_up_with_the_page() {
    let parts = json!({ "parts": { "added": [{ "id": "a", "at": "spot", "title": "New" }] } });
    let parts = Parts::of(parts.as_object().unwrap());
    let added = |place: &[(&str, &str)], around: &[(&str, &str)]| {
        let mut spot = RenderNode::new("spot", RenderNodeKind::Section);
        spot.local = rule(None, Some(Open::Place));
        for (key, value) in place {
            spot.style.set(key, (*value).into());
        }
        let mut root = RenderNode::new("root", RenderNodeKind::Section);
        for (key, value) in around {
            root.style.set(key, (*value).into());
        }
        root.children = vec![spot];
        let visit = Visit {
            spot: None,
            parts: Some(&parts),
            shared: &[],
            picture: &no_picture,
            given: &|_| None,
        };
        let page = fit(root, &visit).unwrap();
        page.children[0].children[0].style.props["padding"].clone()
    };
    let gutter = ("padding", "var(--site-space-xl) var(--site-gutter) 0");
    let gap = ("gap", "var(--site-space-xl)");
    let all = "var(--site-space-xl) var(--site-gutter)";
    assert_eq!(added(&[], &[]), all);
    assert_eq!(added(&[("padding", "2rem 0")], &[]), all);
    // The place, or what is around it, has the gutter already.
    assert_eq!(added(&[gutter, gap], &[]), "0");
    assert_eq!(added(&[gap], &[gutter]), "0");
    let calc = ("padding", "calc(1px + 2px) calc(50% - 560px)");
    assert_eq!(added(&[calc], &[]), "var(--site-space-l) 0");
}

#[test]
fn a_text_without_its_value_is_left_out_and_named() {
    let mut rich = RenderNode::new("rich", RenderNodeKind::Text);
    rich =
        rich.with_rich("<p>In {town}.</p><ul><li>Call {phone}</li><li>Or visit {name}</li></ul>");
    let mut call = RenderNode::new("call", RenderNodeKind::Button);
    call.text = Some("Call us".into());
    call.href = Some("tel:{phone}".into());
    let mut root = RenderNode::new("root", RenderNodeKind::Section);
    root.children = vec![rich, call, text("plain", "{unknown} in {town}")];
    let fill = |phone: &str| {
        let mut page = RenderPage::new("p", "austin", "Austin", root.clone());
        page.seo.title = Some("{name}, {town}".into());
        let value = |name: &str| match name {
            "town" => Some("St <Paul>".to_owned()),
            "phone" => Some(phone.to_owned()),
            "name" => Some("Hill Street".to_owned()),
            _ => None,
        };
        let missing = fill_values(&mut page, &value);
        (page, missing)
    };
    let (page, missing) = fill("");
    assert_eq!(page.seo.title.as_deref(), Some("Hill Street, St <Paul>"));
    let nodes = &page.tree.children;
    assert_eq!(
        nodes[0].text.as_deref(),
        Some("<p>In St &lt;Paul&gt;.</p><ul><li>Or visit Hill Street</li></ul>")
    );
    assert_eq!(nodes[1].text.as_deref(), Some("{unknown} in St <Paul>"));
    let named: Vec<_> = missing
        .iter()
        .map(|m| (m.node.as_str(), m.name.as_str()))
        .collect();
    assert_eq!(named, [("call", "phone"), ("rich", "phone")]);
    let (page, missing) = fill("512 555 0100");
    assert!(missing.is_empty());
    assert_eq!(
        page.tree.children[1].href.as_deref(),
        Some("tel:5125550100")
    );
}

#[test]
fn the_finder_lists_by_region_and_can_ask_for_the_position() {
    let shop = |id: &str, region: &str, town: &str| CollectionItem {
        id: id.into(),
        title: id.into(),
        ..place(&[
            ("region", FieldValue::Text(region.into())),
            ("town", FieldValue::Text(town.into())),
            ("phone", FieldValue::Text("1 2".into())),
        ])
    };
    let all = [
        shop("a", "Texas", "Waco"),
        shop("b", "Maine", "Bath"),
        shop("c", "Texas", "Austin"),
    ];
    let mut found = finder(&all.iter().collect::<Vec<_>>(), None, "en");
    let rows = found.fields["places"]["list"].as_array().unwrap().clone();
    let of = |key: &str| {
        rows.iter()
            .map(|r| r[key]["text"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(of("name"), ["b", "c", "a"]);
    assert_eq!(of("region"), ["Maine", "Texas", ""]);
    assert_eq!(rows[0]["call"]["href"], "tel:12");
    let node = |given: Given| {
        let mut node = RenderNode::new("f", RenderNodeKind::Section);
        node.special = Some(Special::Addon(Box::new(given)));
        node
    };
    assert_eq!(finds(&node(found.clone())), Some(true));
    let drawn = |given: &Given| with_box("<p><b class=\"x-finder\">list</b></p>".into(), given);
    let html = drawn(&found);
    assert!(
        html.starts_with("<p><b class=\"x-finder\"><form class=\"x-find\" role=\"search\"><input")
    );
    assert!(html.contains("placeholder=\"Town, postcode or name\""));
    assert!(html.ends_with("</button></form>list</b></p>"), "{html}");
    found.options.insert("position".into(), json!(false));
    assert!(!drawn(&found).contains("<button"));
    assert_eq!(finds(&node(found)), Some(false));
    assert_eq!(finds(&text("t", "x")), None);
}
