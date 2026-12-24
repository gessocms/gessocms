//! A search in every text of a site, over HTTP.

use super::*;

async fn hits(desk: &Desk, query: &str) -> Vec<String> {
    let path = format!("/sites/s/find?in=all&q={query}");
    let answer = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(answer["next"], Value::Null);
    let text = |hit: &Value, key: &str| hit[key].as_str().unwrap_or_default().to_owned();
    let hits = answer["hits"].as_array().unwrap();
    hits.iter()
        .map(|hit| {
            let words = ["before", "found", "after"].map(|key| text(hit, key));
            let is_live = hit["standing"]["public"].as_bool();
            let state = is_live.map_or("", |live| if live { "live " } else { "draft " });
            format!(
                "{state}{} {}: {}",
                text(hit, "kind"),
                text(hit, "title"),
                words.join("|")
            )
        })
        .collect()
}

#[tokio::test]
async fn a_number_and_words_are_found_wherever_they_stand() {
    let desk = Desk::new().await;
    let body = json!([{ "name": "Body", "key": "body", "type": "richtext" }]);
    let posts = desk.collection("Posts", body).await;
    let post =
        json!({ "title": "Contact", "body": "<p>Call <strong>(555)</strong> 0100 today</p>" });
    desk.live(&posts, post).await;
    let post = json!({ "title": "Opening", "body": "<p>Mondays, <a href=\"tel:5550100\">call us</a></p>" });
    desk.draft(&posts, post).await;
    desk.draft(
        &posts,
        json!({ "title": "東京店", "body": "<p>本日の営業時間は九時から</p>" }),
    )
    .await;
    let mut look = desk
        .owner
        .get("/sites/s/appearance")
        .await
        .expect(200)
        .json();
    look["links"] = json!([{ "label": "Ring us", "href": "https://wa.me/12125550100" }]);
    look["footer"] = json!({ "show": true, "text": "Café Nord, 555-0100", "menu": false });
    desk.owner
        .put("/sites/s/appearance", look)
        .await
        .expect(200);

    let mut found = hits(&desk, "5550100").await;
    found.sort_unstable();
    assert_eq!(
        found,
        [
            "draft item Opening: tel:|5550100|",
            "live item Contact: Call (|555) 0100| today",
            "menu Café Nord, 555-0100: Café Nord, |555-0100|",
            "menu Ring us: https://wa.me/1212|5550100|",
        ]
    );
    assert_eq!(
        hits(&desk, "monday").await,
        ["draft item Opening: |Monday|s, call us"]
    );
    assert_eq!(
        hits(&desk, "cafe").await,
        ["menu Café Nord, 555-0100: |Café| Nord, 555-0100"]
    );
    let phrase = "%E5%96%B6%E6%A5%AD%E6%99%82%E9%96%93";
    assert_eq!(
        hits(&desk, phrase).await,
        ["draft item 東京店: 本日の|営業時間|は九時から"]
    );
    assert_eq!(hits(&desk, "zeppelin").await, [""; 0]);
}

#[tokio::test]
async fn a_search_is_narrowed_and_goes_on_where_it_stopped() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    for n in 0..3 {
        desk.draft(&posts, json!({ "title": format!("Harbor {n}") }))
            .await;
    }
    desk.live(&posts, json!({ "title": "Harbor live" })).await;
    let get = async |query: &str| {
        let path = format!("/sites/s/find?q=harbor&{query}");
        desk.owner.get(&path).await
    };
    let live = get("in=items&status=live").await.expect(200).json();
    assert_eq!(each(&live["hits"], "title"), ["Harbor live"]);
    assert_eq!(live["searched"], json!({ "read": 1, "all": 1 }));
    let mut titles = Vec::new();
    let mut after = String::new();
    loop {
        let page = get(&format!("in=items,pages&limit=3&after={after}")).await;
        let page = page.expect(200).json();
        titles.extend(each(&page["hits"], "title").into_iter().map(str::to_owned));
        match page["next"].as_str() {
            Some(next) => after = next.to_owned(),
            None => break,
        }
    }
    titles.sort_unstable();
    assert_eq!(titles, ["Harbor 0", "Harbor 1", "Harbor 2", "Harbor live"]);
    for (query, field) in [
        ("in=drawers", "in"),
        ("in=all&status=gone", "status"),
        ("in=all&after=%21", "after"),
    ] {
        let refused = get(query).await.expect(422).json();
        assert!(refused["field"] == field, "{refused}");
    }
    let short = desk.owner.get("/sites/s/find?in=all&q=a").await.expect(422);
    assert_eq!(short.json()["field"], "q");
}
