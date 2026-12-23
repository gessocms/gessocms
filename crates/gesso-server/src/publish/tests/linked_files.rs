//! Documents and other files that pages link to are part of the site.

use super::*;

async fn add(pool: &SqlitePool, media: &Path, n: u8, ext: &str, name: &str) -> String {
    let hash = format!("{n:02x}").repeat(32);
    let shard = media.join(&hash[..2]);
    fs::create_dir_all(&shard).unwrap();
    fs::write(shard.join(format!("{hash}.{ext}")), format!("file {n}")).unwrap();
    gesso_db::media::insert(
        pool,
        &gesso_db::media::NewMedia {
            id: &hash,
            kind: "document",
            mime: "application/octet-stream",
            ext,
            bytes: 6,
            width: 0,
            height: 0,
            duration_ms: None,
            original_name: name,
            alt: "",
            uploaded_by: None,
            variants: &[],
        },
    )
    .await
    .unwrap();
    format!("/media/{hash}.{ext}")
}

#[tokio::test]
async fn linked_files_are_copied_and_keep_their_name() {
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let tmp = tempfile::tempdir().unwrap();
    let media = tmp.path().join("data/media");
    let menu = add(&pool, &media, 1, "pdf", "Menu.pdf").await;
    let offer = add(&pool, &media, 2, "docx", "Our \"offer\".docx").await;
    let unused = add(&pool, &media, 3, "zip", "unused.zip").await;
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "btn", "kind": "button", "text": "Menu", "props": { "href": format!("{menu}#page=2") } },
            { "id": "txt", "kind": "rich-text", "text": format!("<p><a href=\"{offer}\">Offer</a></p>") },
        ]
    });
    let id = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &id).await.unwrap();

    let out = tmp.path().join("dist");
    let mut req = request(&out, &tmp.path().join("data"));
    req.media_dir = Some(media);
    publish_site(&pool, req).await.unwrap();
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains(&format!("href=\"{menu}#page=2\"")), "{html}");
    assert!(html.contains(&format!("href=\"{offer}\"")), "{html}");
    let copied = |src: &str| fs::read_to_string(out.join(&src[1..])).ok();
    assert_eq!(copied(&menu).as_deref(), Some("file 1"));
    assert_eq!(copied(&offer).as_deref(), Some("file 2"));
    assert_eq!(copied(&unused), None);
    let headers = fs::read_to_string(out.join("_headers")).unwrap();
    assert!(headers.contains(&format!(
        "{menu}\n  Content-Disposition: inline; filename=\"Menu.pdf\"\n"
    )));
    assert!(headers.contains(&format!(
        "{offer}\n  Content-Disposition: attachment; filename=\"Our _offer_.docx\"; filename*=UTF-8''Our%20%22offer%22.docx\n"
    )));
}

/// A link that nobody can follow is worse than its words alone.
#[tokio::test]
async fn a_link_to_a_deleted_file_becomes_text() {
    let pool = pool().await;
    let site = fixture::site(&pool, "acme.test").await;
    let tmp = tempfile::tempdir().unwrap();
    let media = tmp.path().join("data/media");
    let menu = add(&pool, &media, 1, "pdf", "Menu.pdf").await;
    let offer = add(&pool, &media, 2, "docx", "Offer.docx").await;
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "a", "kind": "link", "text": "Menu", "props": { "href": menu } },
            { "id": "b", "kind": "link", "text": "Offer", "props": { "href": offer } },
            { "id": "txt", "kind": "rich-text", "text":
                format!("<p>See <a href=\"{menu}#page=2\">page 2</a>, <a href=\"{offer}\">this</a>.</p>") },
        ]
    });
    let id = fixture::page(&pool, &site, "", "Home", tree).await;
    published::publish_page(&pool, &id).await.unwrap();
    let out = tmp.path().join("dist");
    let publish = || {
        let mut req = request(&out, &tmp.path().join("data"));
        req.media_dir = Some(media.clone());
        publish_site(&pool, req)
    };
    let read = || fs::read_to_string(out.join("index.html")).unwrap();
    publish().await.unwrap();
    assert_eq!(read().matches(&menu).count(), 2);

    let hash = &menu["/media/".len()..][..64];
    sqlx::query("DELETE FROM media WHERE id = ?")
        .bind(hash)
        .execute(&pool)
        .await
        .unwrap();
    fs::remove_file(media.join(&hash[..2]).join(format!("{hash}.pdf"))).unwrap();
    publish().await.unwrap();
    let html = read();
    assert!(!html.contains(&menu), "{html}");
    assert!(html.contains("<a>Menu</a>"), "{html}");
    let text = format!("<p>See page 2, <a href=\"{offer}\">this</a>.</p>");
    assert!(html.contains(&text), "{html}");
    assert_eq!(html.matches(&offer).count(), 2);
}
