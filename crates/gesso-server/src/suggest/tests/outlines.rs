use super::*;

#[tokio::test]
async fn show() {
    for starter in STARTERS {
        let bench = Bench::with(starter).await;
        let slugs: Vec<String> = sqlx::query_scalar(
            "SELECT '/' || slug FROM pages WHERE page_kind = 'page' UNION ALL
             SELECT * FROM (SELECT c.slug || '/' || i.slug FROM items i JOIN collections c ON c.id = i.collection_id LIMIT 1)
             UNION ALL SELECT slug || '/*' FROM collections WHERE template_page_id IS NOT NULL",
        )
        .fetch_all(&bench.app.pool)
        .await
        .unwrap();
        for slug in slugs {
            let text = bench.read(&slug).await;
            println!("=== {starter} {slug}: {} bytes\n{text}\n", text.len());
        }
    }
}
