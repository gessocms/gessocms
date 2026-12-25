//! An app translates: a copy as a draft of its own, and then its texts.

use super::*;

async fn bench() -> Bench {
    let bench = Bench::with("blog").await;
    let more = json!({ "languages": ["pt-BR", "de"] });
    let path = format!("/sites/{}", bench.site);
    bench.owner.patch(&path, more).await.expect(200);
    bench
}

#[tokio::test]
async fn a_site_with_one_language_says_so() {
    let bench = Bench::with("blog").await;
    let ask = New {
        translation_of: Some("/about"),
        language: Some("pt-BR"),
        ..NEW
    };
    let refused = bench.create(ask).await.unwrap_err().text();
    assert!(refused.contains("one language"), "{refused}");
    let page = bench.read("/about").await;
    assert!(!page.contains("translation"), "{page}");
}

#[tokio::test]
async fn an_app_translates_a_page_and_hears_what_is_left() {
    let bench = bench().await;
    let original = bench.read("/about").await;
    assert!(
        original.contains("translations: none; not in pt-BR, de"),
        "{original}"
    );
    let ask = New {
        title: "Sobre",
        translation_of: Some("/about"),
        language: Some("pt-br"),
        ..NEW
    };
    let done = bench.create(ask).await.unwrap();
    assert_eq!(done.docs[0].address, "/pt-br/sobre");
    let own = bench.read("/pt-br/sobre").await;
    assert!(own.contains("  lang pt-BR"), "{own}");
    assert!(own.contains("translation of /about"), "{own}");
    let left = own.lines().find(|line| line.starts_with("not translated"));
    let left = left.unwrap_or_else(|| panic!("{own}"));
    let places: Vec<&str> = left
        .split(' ')
        .filter(|part| part.starts_with('#'))
        .collect();
    assert!(!places.contains(&"#title") && !places.is_empty(), "{left}");

    // It is a draft of the app, so its texts are there at once.
    let place = places[0];
    let edits =
        json!([{ "at": format!("/pt-br/sobre{place}"), "do": "set", "value": "Quem somos" }]);
    let set = done.set.id.clone();
    let done = bench.edit_in(Some(&set), edits, Map::new()).await.unwrap();
    assert!(done.docs[0].own);
    let own = bench.read("/pt-br/sobre").await;
    let now = own.lines().find(|line| line.starts_with("not translated"));
    assert!(!now.unwrap_or_default().contains(place), "{own}");
    assert!(!own.contains("before the original changed"), "{own}");

    // Then somebody changes the original.
    let page = bench.target("/about").await;
    let block = bench.block(&page, place.trim_start_matches('#')).await;
    let patch = vec![Op::Set {
        id: block,
        prop: "text".into(),
        value: json!("Another title"),
    }];
    bench.person_writes(&bench.user, &page, patch).await;
    let own = bench.read("/pt-br/sobre").await;
    let old = own
        .lines()
        .find(|line| line.starts_with("translated before the original changed"));
    assert!(old.is_some_and(|line| line.contains(place)), "{own}");

    // One of each, and none of what is missing.
    let again = bench.create(ask).await.unwrap_err().text();
    assert!(again.contains("There is a translation"), "{again}");
    let ask = New {
        language: Some("fr"),
        ..ask
    };
    let refused = bench.create(ask).await.unwrap_err().text();
    assert!(refused.contains("en, pt-BR, de"), "{refused}");
}

#[tokio::test]
async fn a_kept_suggestion_makes_a_text_a_translation() {
    let bench = bench().await;
    let ask = New {
        title: "Sobre",
        translation_of: Some("/about"),
        language: Some("pt-BR"),
        ..NEW
    };
    let done = bench.create(ask).await.unwrap();
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let own = bench.read("/pt-br/sobre").await;
    let left = |own: &str| {
        let line = own.lines().find(|line| line.starts_with("not translated"));
        line.unwrap_or_default().to_owned()
    };
    let place = left(&own);
    let place = place
        .split(' ')
        .find(|part| part.starts_with('#'))
        .unwrap()
        .to_owned();
    let edits =
        json!([{ "at": format!("/pt-br/sobre{place}"), "do": "set", "value": "Quem somos" }]);
    let done = bench.edit(edits).await.unwrap();
    assert!(!done.docs[0].own);
    assert!(left(&bench.read("/pt-br/sobre").await).contains(&place));
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let own = bench.read("/pt-br/sobre").await;
    assert!(!left(&own).contains(&place), "{own}");
}

#[tokio::test]
async fn an_entry_is_translated_with_its_fields() {
    let bench = bench().await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let post: String = sqlx::query_scalar(
        "SELECT c.slug || '/' || i.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.route IS NOT NULL AND i.deleted_at IS NULL ORDER BY i.id LIMIT 1",
    )
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    drop(conn);
    let (kind, _) = post.split_once('/').unwrap();
    let fields = json!({ "nothing": "x" });
    let ask = New {
        kind,
        title: "Olá mundo",
        translation_of: Some(&post),
        language: Some("pt-BR"),
        ..NEW
    };
    let wrong = New {
        fields: fields.as_object(),
        ..ask
    };
    let refused = bench.create(wrong).await.unwrap_err().text();
    assert!(refused.contains("\"nothing\""), "{refused}");
    let done = bench.create(ask).await.unwrap();
    let at = format!("{kind}/pt-br/ola-mundo");
    assert_eq!(done.docs[0].address, at);
    let own = bench.read(&at).await;
    assert!(
        own.contains("Olá mundo") && own.contains("lang pt-BR"),
        "{own}"
    );
    let refused = New {
        kind: "page",
        ..ask
    };
    let refused = bench.create(refused).await.unwrap_err().text();
    assert!(refused.contains(&format!("kind {kind}")), "{refused}");

    // A list of what is left, for each that is not in every language.
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    let ask = crate::suggest::find::Ask {
        missing: Some(crate::suggest::find::Missing::Translation),
        limit: 100,
        ..Default::default()
    };
    let found = crate::suggest::find::find(&mut conn, &mut names, ask).await;
    let found = refusal(found).unwrap();
    let line = found.lines().find(|line| line.starts_with(&post));
    assert!(
        line.is_some_and(|line| line.ends_with("not in de")),
        "{found}"
    );
    assert!(found.contains("not in pt-BR, de"), "{found}");
    assert!(!found.contains("/pt-br/"), "{found}");
}

/// A text for a page that is only in one of the languages.
#[tokio::test]
async fn a_page_can_be_in_another_language_alone() {
    let bench = bench().await;
    let ask = New {
        title: "Só aqui",
        language: Some("pt-BR"),
        ..NEW
    };
    let done = bench.create(ask).await.unwrap();
    assert_eq!(done.docs[0].address, "/pt-br/so-aqui");
}
