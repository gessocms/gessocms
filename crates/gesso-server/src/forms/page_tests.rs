//! What visitors see at the address of a form.

use crate::testkit::{App, Person, Reply, SITE};
use axum::http::{header, Method};
use serde_json::{json, Value};

const HERE: &str = "http://localhost:4848";

/// A live site with a theme, a menu and a footer, in the language `lang`.
async fn site(lang: &str) -> (App, Person) {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    sqlx::query("UPDATE sites SET settings_json = ? WHERE id = ?")
        .bind(json!({ "lang": lang }).to_string())
        .bind(SITE)
        .execute(&app.pool)
        .await
        .unwrap();
    let revision = owner.get("/sites/s/appearance").await.json()["revision"].clone();
    let look = json!({
        "revision": revision, "components": [],
        "theme": { "font": "georgia", "ink": "#e8ecf4", "paper": "#1b2430", "accent": "#ffb454" },
        "header": { "line": true }, "footer": { "text": "Lisboa", "menu": true },
        "links": [{ "label": "Sobre", "href": "/sobre" }],
    });
    owner.put("/sites/s/appearance", look).await.expect(200);
    let page = app.page("sobre").await;
    let publish = format!("/pages/{page}/publish");
    owner.post(&publish, json!({})).await.expect(200);
    (app, owner)
}

async fn form(owner: &Person, fields: Value) -> String {
    let body = json!({ "title": "Orçamento & <visita>", "fields": fields });
    let made = owner.post("/sites/s/forms", body).await.expect(201).json();
    format!("/forms/{}", made["id"].as_str().unwrap())
}

fn all_kinds() -> Value {
    json!([
        { "label": "Nome", "kind": "text", "required": true },
        { "label": "Tipo", "kind": "select", "required": true, "options": ["Casa", "Loja"] },
        { "label": "Valor", "kind": "number", "required": false },
        { "label": "E-mail", "kind": "email", "required": true },
        { "label": "Aceito", "kind": "checkbox", "required": false },
        { "label": "Notas", "kind": "textarea", "required": false },
    ])
}

fn in_the_look_of_the_site(page: &Reply) {
    let html = &page.text;
    for part in [
        "<html lang=\"pt-BR\">",
        "html{background:#1b2430;color-scheme:dark}",
        "Georgia",
        "<header class=\"site-header",
        ">Studio</a>",
        "<a href=\"/sobre\">Sobre</a>",
        "<footer class=\"site-footer\"",
        "Lisboa",
    ] {
        assert!(html.contains(part), "{part} missing in {html}");
    }
    assert!(!html.contains("canonical") && !html.contains("aria-current="));
    let header = |name| page.headers[&name].to_str().unwrap().to_owned();
    assert_eq!(header(header::CACHE_CONTROL), "no-store");
    let policy = header(header::CONTENT_SECURITY_POLICY);
    assert!(policy.contains("script-src 'none'"), "{policy}");
    assert!(
        policy.ends_with("form-action 'self'; frame-ancestors 'none'"),
        "{policy}"
    );
}

#[tokio::test]
async fn every_page_of_a_form_has_the_look_menu_and_language_of_the_site() {
    let (app, owner) = site("pt-BR").await;
    let path = form(&owner, all_kinds()).await;
    let good = "field0=Ana&field1=Casa&field2=12.5&field3=ana%40a.test&field5=Oi";

    let shown = app.visit(Method::GET, &path, "", HERE).await.expect(200);
    in_the_look_of_the_site(&shown);
    let title = "Orçamento &amp; &lt;visita&gt;";
    assert!(shown.text.contains(&format!("<title>{title}</title>")));
    assert!(shown.text.contains(&format!("<h1>{title}</h1>")));
    assert!(shown
        .text
        .contains("<button type=\"submit\">Enviar</button>"));

    let home = "<a href=\"/\">Ir para a página inicial</a>";
    let sent = app.visit(Method::POST, &path, good, HERE).await.expect(200);
    in_the_look_of_the_site(&sent);
    assert!(sent.text.contains("<h1>Obrigado</h1>") && sent.text.contains(home));

    let wrong = app.visit(Method::POST, &path, "field0=Ana", HERE).await;
    let wrong = wrong.expect(422);
    in_the_look_of_the_site(&wrong);
    assert!(wrong.text.contains("Verifique os campos marcados."));

    // Another website, more than a form takes, and a closed form.
    let foreign = "https://elsewhere.test";
    let refused = app.visit(Method::POST, &path, good, foreign).await;
    let long = format!("field0={}", "x".repeat(400_000));
    let endless = app.visit(Method::POST, &path, &long, HERE).await;
    for page in [refused.expect(403), endless.expect(413)] {
        in_the_look_of_the_site(&page);
        assert!(page.text.contains("<h1>O formulário não foi enviado</h1>"));
        assert!(page.text.contains(home));
    }
    sqlx::query("UPDATE forms SET active = 0")
        .execute(&app.pool)
        .await
        .unwrap();
    for method in [Method::GET, Method::POST] {
        let closed = app.visit(method, &path, good, HERE).await.expect(404);
        in_the_look_of_the_site(&closed);
        assert!(closed.text.contains("Este formulário está fechado"));
        // Nobody may have approved it yet.
        assert!(!closed.text.contains("Orçamento"), "{}", closed.text);
    }
    let nothing = app.visit(Method::GET, "/forms/nothing", "", HERE).await;
    let nothing = nothing.expect(404).text;
    assert!(nothing.contains("Página não encontrada"), "{nothing}");
    // The page that is filled in is not one to visit.
    let frame = app.visit(Method::GET, "/.gesso-form.json", "", HERE).await;
    assert!(frame.expect(404).text.contains("Página não encontrada"));
}

#[tokio::test]
async fn a_form_says_which_fields_are_wrong_and_which_are_optional() {
    let (app, owner) = site("en").await;
    let path = form(&owner, all_kinds()).await;
    let shown = app
        .visit(Method::GET, &path, "", HERE)
        .await
        .expect(200)
        .text;
    // Nobody has chosen anything yet, and money has cents.
    assert!(shown.contains("required><option value=\"\">Choose…</option><option value=\"Casa\">"));
    assert!(!shown.contains(" selected"));
    assert!(shown.contains("<input type=\"number\" step=\"any\" value=\"\""));
    for (label, optional) in [
        ("Nome", false),
        ("Tipo", false),
        ("Valor", true),
        ("Notas", true),
    ] {
        let mark = format!(">{label} <small>(optional)</small></label>");
        assert_eq!(shown.contains(&mark), optional, "{label}");
    }
    assert!(!shown.contains("aria-invalid=") && !shown.contains("role=\"alert\""));

    let body =
        "field0=%22Ana%22&field1=&field2=12%2C5&field3=ana&field4=yes&field5=%3C%2Ftextarea%3E";
    let wrong = app
        .visit(Method::POST, &path, body, HERE)
        .await
        .expect(422)
        .text;
    for (index, message) in [
        (1, "This field is required."),
        (2, "Enter a number."),
        (3, "Enter an email address, such as name@example.com."),
    ] {
        let told = format!("<strong id=\"field{index}-problem\">{message}</strong>");
        assert!(wrong.contains(&told), "{told} missing in {wrong}");
        let marked = format!("aria-invalid=\"true\" aria-describedby=\"field{index}-problem\"");
        assert!(wrong.contains(&marked), "{marked} missing in {wrong}");
    }
    assert_eq!(wrong.matches("aria-invalid=").count(), 3);
    assert_eq!(wrong.matches("field1-problem\" autofocus").count(), 1);
    assert_eq!(wrong.matches(" autofocus").count(), 1);
    // What was typed is still there, and still text.
    assert!(wrong.contains("value=\"&quot;Ana&quot;\""));
    assert!(wrong.contains(">&lt;/textarea&gt;</textarea>"));
    assert!(wrong.contains("name=\"field4\" checked>"));

    let body = "field0=Ana&field1=Loja&field2=12.5&field3=ana%40a.test";
    let sent = app.visit(Method::POST, &path, body, HERE).await;
    assert!(sent
        .expect(200)
        .text
        .contains("Your answers have been sent."));
    let kept: String = sqlx::query_scalar("SELECT answers FROM form_submissions")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(kept, r#"["Ana","Loja","12.5","ana@a.test","",""]"#);
}

#[tokio::test]
async fn a_form_of_a_site_that_is_not_online_has_no_way_into_the_editor() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let path = form(&owner, all_kinds()).await;
    let shown = app.visit(Method::GET, &path, "", HERE).await.expect(200);
    assert!(shown.text.contains(".site-form") && shown.text.contains("--site-ink:"));
    let body = "field0=Ana&field1=Loja&field3=ana%40a.test";
    let sent = app.visit(Method::POST, &path, body, HERE).await.expect(200);
    assert!(sent.text.contains("<h1>Thank you</h1>"));
    // One main part, for whoever jumps to it: the frame of the site has it.
    for page in [&shown, &sent] {
        assert_eq!(page.text.matches("<main").count(), 1);
        assert_eq!(page.text.matches("</main>").count(), 1);
    }
    // `/` leads to the sign-in page until something is published.
    for page in [shown, sent] {
        assert!(!page.text.contains("href=\"/\""), "{}", page.text);
    }

    // A site whose last page was taken offline keeps its files, without a page.
    let page = app.page("about").await;
    for step in ["publish", "unpublish"] {
        let path = format!("/pages/{page}/{step}");
        owner.post(&path, json!({})).await.expect(200);
    }
    assert!(app.state.public_dir.join(".gesso-form.json").exists());
    let shown = app.visit(Method::GET, &path, "", HERE).await.expect(200);
    let sent = app.visit(Method::POST, &path, body, HERE).await.expect(200);
    for page in [shown, sent] {
        assert!(!page.text.contains("href=\"/\""), "{}", page.text);
    }
}

#[tokio::test]
async fn the_bot_check_is_allowed_only_where_it_is_shown() {
    let (app, owner) = site("en").await;
    let path = form(&owner, all_kinds()).await;
    let settings = json!({ "turnstileSiteKey": "site\"key", "turnstileSecret": "\u{31}" });
    owner
        .patch(&format!("/sites/s{path}"), json!({ "settings": settings }))
        .await
        .expect(204);
    let host = "https://challenges.cloudflare.com";
    let shown = app.visit(Method::GET, &path, "", HERE).await.expect(200);
    let policy = shown.headers[header::CONTENT_SECURITY_POLICY].to_str();
    let policy = policy.unwrap();
    assert!(policy.contains(&format!("script-src {host};")), "{policy}");
    assert!(policy.contains(&format!("frame-src {host};")), "{policy}");
    assert!(shown.text.contains("data-sitekey=\"site&quot;key\""));
    // The page after it runs nothing.
    let trap = app.visit(Method::POST, &path, "_gotcha=x", HERE).await;
    let policy = trap.expect(200).headers[header::CONTENT_SECURITY_POLICY].clone();
    assert!(!policy.to_str().unwrap().contains(host), "{policy:?}");
}
