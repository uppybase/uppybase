//! Tags, groups and environments through the API.

use app::models::{ApiAccess, ApiKey, LogEntry, Monitor, MonitorEnvironment, MonitorGroup, Tag, TagColor, User};
use laravel::model::create;
use laravel::testing::prelude::*;

async fn token(access: ApiAccess) -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user: &User::factory().create().await?,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok(token)
}

async fn logged(event: &str) -> laravel::Result<u64> {
    LogEntry::query().filter(LogEntry::event.eq(event)).count().await
}

#[laravel::test]
async fn each_can_be_created_read_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;

    for (path, kind) in [("tags", "tag"), ("groups", "group"), ("environments", "environment")] {
        let created = app
            .post(format!("/api/v1/{path}"))
            .token(&token)
            .json(json!({ "name": "  Acme " }))
            .await;
        created.assert_created().assert_json_path("name", "Acme");
        let url = format!("/api/v1/{path}/{}", created.json()["id"].as_str().unwrap());

        app.get(&url)
            .token(&token)
            .await
            .assert_ok()
            .assert_exact_json(created.json());
        app.get(format!("/api/v1/{path}"))
            .token(&token)
            .await
            .assert_ok()
            .assert_exact_json(json!([created.json()]));

        app.put(&url)
            .token(&token)
            .json(json!({ "name": "ACME" }))
            .await
            .assert_ok()
            .assert_json_path("name", "ACME");
        app.delete(&url).token(&token).await.assert_no_content();
        app.get(&url).token(&token).await.assert_not_found();

        for action in ["created", "updated", "deleted"] {
            let event = format!("{kind}.{action}");
            assert_eq!(logged(&event).await?, 1, "{event}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn sending_the_same_again_changes_and_logs_nothing(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;
    let tag = create!(Tag {
        name: "web",
        color: TagColor::Pink
    })
    .await?;
    let group = create!(MonitorGroup { name: "Acme" }).await?;
    let environment = create!(MonitorEnvironment {
        name: "Staging",
        color: TagColor::Pink
    })
    .await?;

    for (url, name) in [
        (format!("/api/v1/tags/{}", tag.id), "web"),
        (format!("/api/v1/groups/{}", group.id), "Acme"),
        (format!("/api/v1/environments/{}", environment.id), "Staging"),
    ] {
        app.put(url)
            .token(&token)
            .json(json!({ "name": name }))
            .await
            .assert_ok();
    }

    assert_eq!(Tag::find_or_fail(tag.id).await?.color, TagColor::Pink);
    assert_eq!(
        MonitorEnvironment::find_or_fail(environment.id).await?.color,
        TagColor::Pink
    );
    for event in ["tag.updated", "group.updated", "environment.updated"] {
        assert_eq!(logged(event).await?, 0, "{event}");
    }

    Ok(())
}

#[laravel::test]
async fn a_color_is_taken_over_or_picked_from_the_name(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;
    let create = async |path: &str, body: serde_json::Value| {
        app.post(format!("/api/v1/{path}"))
            .token(&token)
            .json(body)
            .await
            .json()["color"]
            .clone()
    };

    assert_eq!(
        create("tags", json!({ "name": "web", "color": "orange" })).await,
        "orange"
    );
    assert_eq!(
        create("tags", json!({ "name": "api" })).await,
        json!(TagColor::for_name("api"))
    );
    assert_eq!(create("environments", json!({ "name": "Production" })).await, "indigo");

    app.post("/api/v1/tags")
        .token(&token)
        .json(json!({ "name": "db", "color": "green" }))
        .await
        .assert_invalid(&["color"]);

    Ok(())
}

#[laravel::test]
async fn a_name_that_is_taken_gives_the_id_of_what_has_it(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;
    let tag = create!(Tag { name: "Acme" }).await?.id;
    let group = create!(MonitorGroup { name: "Acme" }).await?.id;
    let environment = create!(MonitorEnvironment { name: "Acme" }).await?.id;
    let others = [
        ("tags", tag, Tag::factory().create().await?.id),
        ("groups", group, MonitorGroup::factory().create().await?.id),
        (
            "environments",
            environment,
            MonitorEnvironment::factory().create().await?.id,
        ),
    ];

    for (path, id, other) in others {
        app.post(format!("/api/v1/{path}"))
            .token(&token)
            .json(json!({ "name": "acme" }))
            .await
            .assert_status(409)
            .assert_json_path("id", id.to_string())
            .assert_json_path_where("message", |message: String| message.ends_with("already has this name."));
        app.put(format!("/api/v1/{path}/{other}"))
            .token(&token)
            .json(json!({ "name": "ACME" }))
            .await
            .assert_status(409)
            .assert_json_path("id", id.to_string());
    }

    Ok(())
}

#[laravel::test]
async fn deleting_one_in_use_leaves_its_monitors(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;
    let tag = Tag::factory().create().await?;
    let group = MonitorGroup::factory().create().await?;
    let environment = MonitorEnvironment::factory().create().await?;
    let monitor = create!(Monitor::factory() {
        group_id: Some(group.id),
        environment_id: Some(environment.id),
    })
    .await?;
    monitor.tags().attach(&tag).await?;

    for url in [
        format!("/api/v1/tags/{}", tag.id),
        format!("/api/v1/groups/{}", group.id),
        format!("/api/v1/environments/{}", environment.id),
    ] {
        app.delete(url).token(&token).await.assert_no_content();
    }

    app.get(format!("/api/v1/monitors/{}", monitor.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("tags", json!([]))
        .assert_json_path("group", json!(null))
        .assert_json_path("environment", json!(null));

    Ok(())
}

#[laravel::test]
async fn names_are_required_and_short(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Write).await?;

    for (path, longest) in [("tags", 32), ("groups", 64), ("environments", 32)] {
        for name in [String::new(), "   ".into(), "a".repeat(longest + 1)] {
            app.post(format!("/api/v1/{path}"))
                .token(&token)
                .json(json!({ "name": name }))
                .await
                .assert_invalid(&["name"]);
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_read_key_only_reads(app: Application) -> laravel::Result<()> {
    let token = token(ApiAccess::Read).await?;

    for path in ["tags", "groups", "environments"] {
        app.get(format!("/api/v1/{path}")).token(&token).await.assert_ok();
        app.post(format!("/api/v1/{path}"))
            .token(&token)
            .json(json!({ "name": "Acme" }))
            .await
            .assert_forbidden();
    }

    Ok(())
}
