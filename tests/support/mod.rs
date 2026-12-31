//! What the tests of a configuration that is sent as a whole have in common.
#![allow(dead_code)]

use app::models::{ApiAccess, ApiKey, ManagedBy, User};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

pub const APPLY: &str = "/api/v1/apply";
pub const PREVIEW: &str = "/api/v1/apply/preview";

pub struct Client<'a> {
    pub app: &'a Application,
    pub write: String,
    pub read: String,
}

async fn key(user: &User, access: ApiAccess) -> laravel::Result<String> {
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok(token)
}

pub async fn key_with(access: ApiAccess) -> laravel::Result<String> {
    key(&User::factory().create().await?, access).await
}

impl<'a> Client<'a> {
    pub async fn new(app: &'a Application) -> laravel::Result<Self> {
        let user = User::factory().create().await?;

        Ok(Self {
            app,
            write: key(&user, ApiAccess::Write).await?,
            read: key(&user, ApiAccess::Read).await?,
        })
    }

    pub async fn send(&self, path: &str, token: &str, document: &Value) -> TestResponse {
        self.app.post(path).token(token).json(document).await
    }

    pub async fn apply(&self, document: &Value) -> Value {
        let answer = self.send(APPLY, &self.write, document).await;

        answer.assert_ok().json()
    }

    pub async fn preview(&self, document: &Value) -> Value {
        let answer = self.send(PREVIEW, &self.write, document).await;

        answer.assert_ok().json()
    }

    /// Applies the document after a preview that has to say the same, and once more, which has to do nothing.
    pub async fn settle(&self, document: &Value) -> Value {
        let preview = self.preview(document).await;
        let applied = self.apply(document).await;
        assert_eq!(told(&applied), told(&preview));
        assert_eq!(applied["fingerprint"], preview["fingerprint"]);

        let again = self.apply(document).await;
        assert_eq!(again["changed"], false, "{again}");

        applied
    }

    /// Both endpoints say no, for the same reason.
    pub async fn refused(&self, status: u16, code: &str, document: &Value) -> Value {
        let preview = self.send(PREVIEW, &self.write, document).await;
        let preview = preview.assert_status(status).json();
        let applied = self.send(APPLY, &self.write, document).await;
        let applied = applied.assert_status(status).json();

        assert_eq!(applied["code"], code, "{applied}");
        assert_eq!(applied, preview);

        applied
    }
}

/// The items without the ids, which a preview does not know of new records.
fn told(answer: &Value) -> Value {
    let mut items = answer["items"].clone();
    for item in items.as_array_mut().unwrap() {
        item["id"] = Value::Null;
    }

    items
}

pub fn document(parts: Value) -> Value {
    let mut document = json!({ "version": 1, "managed_by": { "tool": "uppy", "scope": "production" } });
    for (name, value) in parts.as_object().unwrap() {
        document[name] = value.clone();
    }

    document
}

pub fn ours() -> ManagedBy {
    ManagedBy {
        tool: "uppy".to_owned(),
        scope: Some("production".to_owned()),
    }
}

pub fn ping(key: &str) -> Value {
    json!({ "key": key, "name": key, "probe": { "type": "ping", "host": "example.com" } })
}

pub fn paths(refusal: &Value) -> Vec<&str> {
    let errors = refusal["errors"].as_array().unwrap();

    errors.iter().map(|error| error["path"].as_str().unwrap()).collect()
}

/// The key and the action of every item in an answer.
pub fn actions(answer: &Value) -> Vec<(&str, &str)> {
    let items = answer["items"].as_array().unwrap();

    items
        .iter()
        .map(|item| (item["key"].as_str().unwrap_or("-"), item["action"].as_str().unwrap()))
        .collect()
}

/// The changes of the item with this key.
pub fn changes<'a>(answer: &'a Value, key: &str) -> &'a Value {
    let items = answer["items"].as_array().unwrap();
    let item = items.iter().find(|item| item["key"] == key);

    &item.unwrap_or_else(|| panic!("nothing about {key} in {answer}"))["changes"]
}
