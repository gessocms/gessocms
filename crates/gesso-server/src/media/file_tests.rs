//! Documents, audio and video over HTTP.

use super::inspect::samples;
use super::tests::{
    delete, env, env_custom, env_with, files_under, get, media_rows, png, send, upload, upload_req,
};
use super::tests::{Env, Reply};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};

const CSRF: &str = super::tests::CSRF;

fn sent(method: &str, path: &str, cookie: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::COOKIE, format!("{cookie}; gesso_csrf={CSRF}"))
        .header("x-csrf-token", CSRF)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn change(env: &Env, item: &Value, body: Value) -> Reply {
    let path = format!("/api/editor/media/{}", item["id"].as_str().unwrap());
    send(&env.app, sent("PATCH", &path, &env.editor, &body)).await
}

async fn added(env: &Env, name: &str, bytes: &[u8]) -> Value {
    let r = upload(env, &env.editor, name, bytes).await;
    let text = String::from_utf8_lossy(&r.body).into_owned();
    assert_eq!(r.status, StatusCode::CREATED, "{name}: {text}");
    r.json()
}

fn src(item: &Value) -> &str {
    item["src"].as_str().unwrap()
}

#[tokio::test]
async fn every_type_is_stored_as_it_is_and_served_without_running() {
    let env = env().await;
    for (name, ext, bytes) in samples::all() {
        let item = added(&env, name, &bytes).await;
        assert_eq!(item["name"], name);
        assert_eq!(item["bytes"], bytes.len());
        let src = src(&item);
        assert!(src.ends_with(&format!(".{ext}")), "{src}");
        let r = send(&env.app, get(src, None)).await;
        assert_eq!(r.status, StatusCode::OK, "{name}");
        assert_eq!(r.body, bytes, "{name}");
        assert_eq!(r.header("x-content-type-options"), "nosniff");
        assert_eq!(r.header("content-type"), item["mime"].as_str().unwrap());
        let policy = r.header("content-security-policy");
        assert!(policy.contains("default-src 'none'"), "{name}: {policy}");
        assert!(policy.ends_with("sandbox"), "{name}: {policy}");
        assert!(r.header("cache-control").contains("immutable"));
        // Only what a browser can show opens; the rest is saved to disk.
        let shown = r.headers.get("content-disposition");
        let shown = shown.map(|v| v.to_str().unwrap().to_owned());
        match item["kind"].as_str().unwrap() {
            "audio" | "video" => assert_eq!(shown, None),
            _ if ext == "pdf" => {
                assert_eq!(shown.unwrap(), "inline; filename=\"Menu.pdf\"");
                assert_eq!(r.header("x-frame-options"), "SAMEORIGIN");
            }
            _ => assert_eq!(shown.unwrap(), format!("attachment; filename=\"{name}\"")),
        }

        let part = Request::get(src)
            .header(header::RANGE, "bytes=2-5")
            .body(Body::empty())
            .unwrap();
        let part = send(&env.app, part).await;
        assert_eq!(part.status, StatusCode::PARTIAL_CONTENT, "{name}");
        assert_eq!(part.body, bytes[2..6]);
        assert!(part.headers.contains_key("content-security-policy"));
    }
    let spooled = files_under(&env.dir.path().join("uploads"));
    assert!(spooled.is_empty(), "{spooled:?}");
}

/// Nothing here may be stored in a way a browser would run in the origin of
/// the site or of the editor.
#[tokio::test]
async fn hostile_files_are_refused_or_harmless() {
    let env = env().await;
    let page = b"<!DOCTYPE html><html><script>alert(document.cookie)</script></html>";
    let script = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let spaced = [" ".repeat(3000).as_bytes(), page].concat();
    for (name, bytes) in [
        ("invoice.pdf", &page[..]),
        ("notes.txt", page),
        ("table.csv", page),
        ("en.vtt", page),
        ("song.mp3", page),
        ("film.mp4", page),
        ("notes.txt", &spaced),
        (
            "feed.xml",
            b"<?xml version=\"1.0\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"/>",
        ),
        ("app.js", b"alert(1)"),
        ("page.html", b"plain words"),
        ("setup.exe", b"MZ\x90\x00\x03"),
        ("run.txt", b"#!/bin/sh\0"),
    ] {
        let r = upload(&env, &env.owner, name, bytes).await;
        assert!(r.status.is_client_error(), "{name}: {}", r.status);
    }
    // A drawing is written again without its script, whatever it is called.
    let r = upload(&env, &env.owner, "report.pdf", script).await;
    if r.status.is_success() {
        let shown = send(&env.app, get(src(&r.json()), None)).await;
        assert!(!String::from_utf8_lossy(&shown.body).contains("alert"));
        assert_eq!(shown.header("content-type"), "image/svg+xml");
    }

    // Files that are two things at once are served as the harmless one.
    let mut both = b"%PDF-1.4\n<html><script>alert(1)</script></html>\n".to_vec();
    both.extend(&samples::pdf("app.alert(1)")[9..]);
    let mut tagged = b"ID3\x04\0\0\0\0\x02\0<html><script>alert(1)</script>".to_vec();
    tagged.resize(10 + 256, 0);
    tagged.extend(samples::mp3(20));
    let mut film = samples::video();
    film.extend((8 + page.len() as u32).to_be_bytes());
    film.extend(b"free");
    film.extend(page);
    for (name, bytes, mime) in [
        ("both.html.pdf", both, "application/pdf"),
        ("tagged.mp3", tagged, "audio/mpeg"),
        ("film.mp4", film, "video/mp4"),
    ] {
        let item = added(&env, name, &bytes).await;
        let r = send(&env.app, get(src(&item), None)).await;
        assert_eq!(r.header("content-type"), mime);
        assert_eq!(r.header("x-content-type-options"), "nosniff");
        assert!(r.header("content-security-policy").ends_with("sandbox"));
        // No other extension serves the same bytes as something else.
        let stem = src(&item).rsplit_once('.').unwrap().0;
        for ext in ["html", "svg", "txt", "js", "htm", ""] {
            let r = send(&env.app, get(&format!("{stem}.{ext}"), None)).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{ext}");
        }
    }
}

#[tokio::test]
async fn a_download_is_named_after_what_the_file_is() {
    let env = env().await;
    let item = added(&env, "holiday.html", &samples::docx()).await;
    assert_eq!(item["name"], "holiday.docx");
    let r = change(&env, &item, json!({"name": "Größe \"neu\"\r\nX: 1.exe"})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["name"], "Größe neuX: 1.docx");
    let r = send(&env.app, get(src(&item), None)).await;
    assert_eq!(
        r.header("content-disposition"),
        "attachment; filename=\"Gr__e neuX: 1.docx\"; \
         filename*=UTF-8''Gr%C3%B6%C3%9Fe%20neuX%3A%201.docx"
    );
    let r = change(&env, &item, json!({"name": "  "})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn each_kind_has_its_own_size_limit() {
    let env = env_with(|c| {
        c.media_max_bytes = 2000;
        c.media_max_document_bytes = 4000;
        c.media_max_av_bytes = 20_000;
    })
    .await;
    let text = |n: usize| vec![b'a'; n];
    added(&env, "a.txt", &text(3900)).await;
    let r = upload(&env, &env.owner, "b.txt", &text(4100)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let why = r.json()["message"].as_str().unwrap().to_owned();
    assert!(why.contains("a document 4 KB"), "{why}");
    added(&env, "a.wav", &samples::wav(2)).await;
    let r = upload(&env, &env.owner, "b.wav", &samples::wav(4)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let mut photo = png(20, 20);
    photo.resize(2500, 0);
    let r = upload(&env, &env.owner, "b.png", &photo).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let list = send(&env.app, get("/api/editor/media", Some(&env.viewer))).await;
    assert_eq!(
        list.json()["limits"],
        json!({"image": 2000, "document": 4000, "audio": 20_000, "video": 20_000})
    );
}

#[tokio::test]
async fn long_uploads_do_not_keep_photos_waiting() {
    let env = env_custom(
        |c| c.media_max_bytes = 100_000,
        |m| m.large_uploads = std::sync::Arc::new(tokio::sync::Semaphore::new(0)),
    )
    .await;
    let mut film = upload_req(Some(&env.owner), true, "a.wav", &samples::wav(30), None);
    film.headers_mut()
        .insert(header::CONTENT_LENGTH, (240 * 1024).into());
    let r = send(&env.app, film).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    added(&env, "a.png", &png(20, 20)).await;
}

#[tokio::test]
async fn the_library_can_be_filtered_by_kind() {
    let env = env().await;
    for (name, _, bytes) in samples::all() {
        added(&env, name, &bytes).await;
    }
    added(&env, "a.png", &png(20, 20)).await;
    let count = |query: &'static str| {
        let env = &env;
        async move {
            let path = format!("/api/editor/media?{query}");
            let r = send(&env.app, get(&path, Some(&env.viewer))).await;
            assert_eq!(r.status, StatusCode::OK, "{query}");
            r.json()["items"].as_array().unwrap().len()
        }
    };
    assert_eq!(count("kind=image").await, 1);
    assert_eq!(count("kind=document").await, 9);
    assert_eq!(count("kind=audio").await, 4);
    assert_eq!(count("kind=video").await, 2);
    assert_eq!(count("mime=application%2Fpdf").await, 1);
    assert_eq!(count("kind=document&q=offer").await, 1);
    let r = send(
        &env.app,
        get("/api/editor/media?kind=script", Some(&env.viewer)),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_video_has_captions_that_are_kept_while_it_needs_them() {
    let env = env().await;
    let film = added(&env, "film.mp4", &samples::video()).await;
    assert_eq!(film["durationMs"], 2500);
    assert_eq!(
        (&film["width"], &film["height"]),
        (&json!(640), &json!(360))
    );
    let english = added(&env, "en.vtt", b"WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n").await;
    let german = added(
        &env,
        "de.vtt",
        b"WEBVTT\n\n00:00.000 --> 00:01.000\nHallo\n",
    )
    .await;
    let captions = json!([
        {"mediaId": english["id"], "language": "en", "label": "English", "default": true},
        {"mediaId": german["id"], "language": "de"},
    ]);
    let r = change(&env, &film, json!({ "captions": captions })).await;
    assert_eq!(r.status, StatusCode::OK);
    let shown = r.json()["captions"].clone();
    assert_eq!(shown[0]["src"], english["src"]);
    assert_eq!(shown[0]["default"], true);
    assert_eq!(
        shown[1]["label"], "de",
        "the tag stands in for a missing name"
    );
    let path = format!("/api/editor/media/{}", film["id"].as_str().unwrap());
    let again = send(&env.app, get(&path, Some(&env.viewer))).await.json();
    assert_eq!(again["captions"], shown);

    // The file is in use now, and says by what.
    let id = german["id"].as_str().unwrap();
    let r = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.owner),
    )
    .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.json()["message"]
        .as_str()
        .unwrap()
        .contains("the captions of \"film.mp4\""));
    let unused = send(
        &env.app,
        get("/api/editor/media?unused=true", Some(&env.viewer)),
    )
    .await;
    let unused = unused.json()["items"].clone();
    assert_eq!(
        unused.as_array().unwrap().len(),
        1,
        "only the film: {unused}"
    );

    for (to, captions) in [
        (&film, json!([{"mediaId": film["id"], "language": "en"}])),
        (
            &film,
            json!([{"mediaId": english["id"], "language": "not a language"}]),
        ),
        (
            &film,
            json!([{"mediaId": english["id"], "language": "en"}, {"mediaId": german["id"], "language": "EN"}]),
        ),
        (
            &film,
            json!([{"mediaId": "0".repeat(64), "language": "en"}]),
        ),
        (
            &english,
            json!([{"mediaId": german["id"], "language": "de"}]),
        ),
    ] {
        let r = change(&env, to, json!({ "captions": captions })).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{captions}");
    }
    let r = change(&env, &film, json!({"captions": []})).await;
    assert_eq!(r.json()["captions"], json!([]));
    let r = send(
        &env.app,
        delete(&format!("/api/editor/media/{id}"), &env.owner),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn an_upload_that_was_cut_off_is_cleared_away_later() {
    let env = env().await;
    let dir = env.dir.path().join("uploads");
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("upload-0000000000000001.part");
    let new = dir.join("upload-0000000000000002.part");
    let other = dir.join("something else");
    let library = env.dir.path().join("media");
    std::fs::create_dir_all(library.join("ab")).unwrap();
    let cut = library.join("ab/.tmp-0000000000000001");
    let file = library.join("ab/a file");
    for path in [&old, &new, &other, &cut, &file] {
        std::fs::write(path, b"x").unwrap();
    }
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    for path in [&old, &other, &cut, &file] {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(past).unwrap();
    }
    super::upload::sweep(&dir, &library).await;
    assert!(!old.exists() && new.exists() && other.exists());
    assert!(!cut.exists() && file.exists());
}

/// The server was stopped between the files and their row, or between the row
/// and its files. The next start looks at those, and at nothing else.
#[tokio::test]
async fn files_that_a_stop_cut_off_are_gone_after_the_next_start() {
    let env = env().await;
    let (dir, media) = (env.dir.path(), &env.state.media);
    let marks = || {
        let all = std::fs::read_dir(dir.join("uploads")).unwrap().flatten();
        all.filter(|e| e.file_name().to_string_lossy().starts_with("unsettled-"))
            .count()
    };
    let kept = added(&env, "kept.pdf", &samples::pdf("1")).await;
    let kept = kept["id"].as_str().unwrap().to_owned();
    let gone = added(&env, "gone.pdf", &samples::pdf("2")).await;
    let gone = gone["id"].as_str().unwrap().to_owned();
    assert_eq!(marks(), 0, "nothing is left to settle");
    let before = media.space.used().await;
    let one = std::fs::metadata(dir.join(format!("media/{}/{gone}.pdf", &gone[..2])));
    let one = one.unwrap().len();

    let half = "ab".repeat(32);
    let shard = dir.join("media/ab");
    std::fs::create_dir_all(&shard).unwrap();
    let written = [
        format!("{half}-480.png"),
        format!("{half}-480.webp"),
        format!(".tmp-{half}-0000000000000001"),
    ];
    for name in &written {
        std::fs::write(shard.join(name), b"x").unwrap();
    }
    let strange = shard.join(format!("{}.png", "ab".repeat(31) + "cd"));
    std::fs::write(&strange, b"by hand").unwrap();
    for id in [&half, &gone, &kept] {
        super::going(&env.state, id).await;
    }
    sqlx::query("DELETE FROM media WHERE id = ?")
        .bind(&gone)
        .execute(&env.pool)
        .await
        .unwrap();
    super::marks::settle(&env.state).await;
    assert!(written.iter().all(|name| !shard.join(name).exists()));
    assert!(strange.exists(), "nobody said that this one is cut off");
    let file = |id: &str| dir.join(format!("media/{}/{id}.pdf", &id[..2]));
    assert!(file(&kept).exists() && !file(&gone).exists());
    assert_eq!(marks(), 0);
    assert_eq!(media.space.used().await, before - one - 3);
}

#[tokio::test]
async fn a_large_file_is_never_held_in_memory() {
    let env = env_with(|c| c.media_max_av_bytes = 64 << 20).await;
    // 24 MiB of silence, checked by reading its headers.
    let item = added(&env, "long.wav", &samples::wav(3 * 1024)).await;
    assert_eq!(item["durationMs"], 3 * 1024 * 1000);
    assert_eq!(media_rows(&env).await, 1);
    let r = upload(&env, &env.owner, "same.wav", &samples::wav(3 * 1024)).await;
    assert_eq!(r.status, StatusCode::OK, "the same bytes are one file");
}

#[tokio::test]
async fn a_file_is_replaced_in_links_fields_and_formatted_text() {
    use gesso_core::content::{new_id, Node, Page, Site};

    let env = env().await;
    let old = added(&env, "Prices.pdf", &samples::pdf("1")).await;
    let new = added(&env, "Prices 2.docx", &samples::docx()).await;
    let photo = added(&env, "a.png", &png(20, 20)).await;
    let site = Site {
        id: new_id(),
        name: "Example".into(),
        domain: "example.test".into(),
        settings: Default::default(),
        created_at: 0,
    };
    let site = gesso_db::sites::create(&env.pool, site).await.unwrap();
    let text = format!("<p><a href=\"{}\">Prices</a></p>", src(&old));
    let tree = json!({
        "id": new_id(), "kind": "root", "children": [
            {"id": new_id(), "kind": "text", "text": text, "style": {}},
        ],
    });
    let button = new_id();
    let mut seo = serde_json::Map::new();
    seo.insert(
        "nodes".into(),
        json!({ (button.clone()): {"href": src(&old)} }),
    );
    let page = Page {
        id: new_id(),
        site_id: site.id,
        slug: "prices".into(),
        title: "Prices".into(),
        tree: serde_json::from_value::<Node>(tree).unwrap(),
        seo,
        updated_at: 0,
    };
    let page = gesso_db::pages::create(&env.pool, page).await.unwrap();
    let path = format!("/api/editor/media/{}/replace", old["id"].as_str().unwrap());
    let to = |item: &Value| json!({"replacementId": item["id"]});
    let r = send(&env.app, sent("POST", &path, &env.editor, &to(&photo))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = send(&env.app, sent("POST", &path, &env.editor, &to(&new))).await;
    assert_eq!(r.json()["referencesUpdated"], 2);
    let page = gesso_db::pages::get(&env.pool, &page.id)
        .await
        .unwrap()
        .unwrap();
    let text = page.tree.children[0].text.as_deref().unwrap();
    assert!(
        text.contains(src(&new)) && !text.contains(src(&old)),
        "{text}"
    );
    assert_eq!(page.seo["nodes"][&button]["href"], new["src"]);
}
