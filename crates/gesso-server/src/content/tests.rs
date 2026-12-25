//! Collections and items as people use them, over HTTP.

mod along;
mod find;
mod items;
mod limits;
mod page_templates;
mod preview;
mod publishing;
mod schema;
mod templates;
mod workspace;

use crate::testkit::{App, Person};
use serde_json::{json, Value};

/// Collections of one site and shortcuts to fill them.
struct Desk {
    app: App,
    owner: Person,
}

impl Desk {
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        Self { app, owner }
    }

    /// A collection with a title and these further fields.
    async fn collection(&self, name: &str, fields: Value) -> String {
        let made = self
            .owner
            .post("/sites/s/collections", json!({ "name": name }))
            .await
            .expect(201);
        let id = id(&made.json());
        for field in fields.as_array().unwrap() {
            self.owner
                .post(&format!("/collections/{id}/fields"), field.clone())
                .await
                .expect(201);
        }
        id
    }

    async fn draft(&self, collection: &str, data: Value) -> Value {
        self.owner
            .post(
                &format!("/collections/{collection}/items"),
                json!({ "data": data }),
            )
            .await
            .expect(201)
            .json()
    }

    async fn live(&self, collection: &str, data: Value) -> Value {
        let made = self.draft(collection, data).await;
        let path = format!("/items/{}/publish", id(&made));
        self.owner.post(&path, json!({})).await.expect(200);
        self.item(&id(&made)).await
    }

    async fn item(&self, id: &str) -> Value {
        self.owner
            .get(&format!("/items/{id}"))
            .await
            .expect(200)
            .json()
    }

    async fn fields(&self, collection: &str) -> Vec<Value> {
        let path = format!("/collections/{collection}");
        let got = self.owner.get(&path).await.expect(200).json();
        got["fields"].as_array().unwrap().clone()
    }

    async fn field_id(&self, collection: &str, key: &str) -> String {
        let fields = self.fields(collection).await;
        id(fields.iter().find(|f| f["key"] == key).unwrap())
    }

    /// What anyone reads: `/api/v1/...`.
    async fn public(&self, path: &str) -> crate::testkit::Reply {
        self.owner.get(&format!("/api/v1{path}")).await
    }
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// One value of every row.
fn each<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    let rows = rows.as_array().unwrap();
    rows.iter().map(|row| row[key].as_str().unwrap()).collect()
}
