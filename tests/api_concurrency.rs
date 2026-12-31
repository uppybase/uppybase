//! Requests at the same moment. The other tests each run in one transaction that is never committed, where nothing can
//! get in the way of anything, so these make a database, use it and drop it again.

use std::collections::BTreeSet;

use app::actions::group_holdings::Holdings;
use app::actions::probes::Outcome;
use app::actions::{identity, maintenance, monitors, names, offboarding};
use app::models::{
    ApiKey, LogEntry, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, NotificationChannel,
    Service, StatusPage, Tag, User,
};
use laravel::config::database::Source;
use laravel::db::{self, AssertSqlSafe};
use laravel::model::{create, update};
use laravel::task;
use laravel::testing::prelude::*;
use serde_json::Value;

const AT_ONCE: usize = 8;

async fn token() -> laravel::Result<String> {
    let user = User::factory().create().await?;
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user: &user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

async fn admin_sql(url: &str, statements: &[String]) -> laravel::Result<()> {
    let app = app::testing::configure_committing()
        .with_env("DATABASE_URL", url)
        .create();

    app.scope(async || {
        for sql in statements {
            db::default_connection()?
                .query(AssertSqlSafe(sql.clone()))
                .unprepared()
                .await?;
        }

        Ok(())
    })
    .await
}

/// Runs the test on a database of its own, named after the one the other tests copy.
async fn on_a_database_of_its_own(
    name: &str,
    test: impl AsyncFnOnce(&Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    let Source::Url(url) = &laravel::config().database.connections["postgres"].source else {
        panic!("the tests connect with a URL");
    };
    let (server, database) = url.rsplit_once('/').unwrap();
    let database = format!("{}_{name}", database.split('?').next().unwrap());
    let drop = format!("DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)");

    admin_sql(
        url,
        &[
            drop.clone(),
            format!("CREATE DATABASE \"{database}\" TEMPLATE template0"),
        ],
    )
    .await?;

    let app = app::testing::configure_committing()
        .with_env("DATABASE_URL", format!("{server}/{database}"))
        .create();
    let result = app
        .scope(async || {
            app.command("migrate --force").await.assert_successful();

            test(&app).await
        })
        .await;

    admin_sql(url, &[drop]).await?;

    result
}

#[laravel::test]
async fn the_same_request_sent_at_once_makes_one_record(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("same_request", async |app| {
        let token = token().await?;
        let monitor = Monitor::factory().create().await?;
        let requests = [
            (
                "monitors",
                json!({
                    "name": "Shop",
                    "probe": { "type": "http", "url": "https://shop.example.com" },
                    "tags": [{ "name": "client", "color": "blue" }, { "name": "production" }],
                    "group": "Webshops",
                    "environment": "Production",
                }),
            ),
            (
                "services",
                json!({ "name": "Shop", "group": "Shops", "roles": [{ "kind": "frontend", "monitors": [{ "id": monitor.id }] }] }),
            ),
            (
                "status-pages",
                json!({ "name": "Shop", "slug": "shop", "monitor_ids": [monitor.id] }),
            ),
            (
                "notification-channels",
                json!({ "name": "Ops", "kind": "email", "to": "ops@example.com" }),
            ),
            (
                "maintenance-windows",
                json!({
                    "title": "Move",
                    "starts_at": "2030-01-01T10:00:00Z",
                    "ends_at": "2030-01-01T11:00:00Z",
                    "monitor_ids": [monitor.id],
                }),
            ),
        ];

        for (resource, body) in requests {
            let answers = task::map(0..AT_ONCE, AT_ONCE, async |_| {
                let response = app
                    .put(format!("/api/v1/{resource}/by-key/shop"))
                    .token(&token)
                    .json(&body)
                    .await;

                Ok::<_, laravel::Error>((response.status().as_u16(), response.text()))
            })
            .await?;

            let mut statuses: Vec<u16> = answers.iter().map(|(status, _)| *status).collect();
            statuses.sort();
            let mut expected = vec![200; AT_ONCE - 1];
            expected.push(201);
            assert_eq!(statuses, expected, "{resource}: {answers:?}");

            let ids: BTreeSet<String> = answers
                .iter()
                .map(|(_, body)| serde_json::from_str::<Value>(body).unwrap()["id"].to_string())
                .collect();
            assert_eq!(ids.len(), 1, "{resource}");
        }

        assert_eq!(LogEntry::query().filter(LogEntry::event.eq("monitor.created")).count().await?, 1);
        assert_eq!(LogEntry::query().filter(LogEntry::event.eq("monitor.updated")).count().await?, 0);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn deploys_that_start_at_once_share_one_window(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("same_deploy", async |app| {
        let token = token().await?;
        let monitor = Monitor::factory().create().await?;
        let url = "/api/v1/maintenance-windows/by-key/deploy";
        let start = json!({ "title": "Deploy", "duration_minutes": 15, "monitor_ids": [monitor.id] });
        let start_at_once = async || {
            let mut statuses = task::map(0..AT_ONCE, AT_ONCE, async |_| {
                let response = app.put(url).token(&token).json(&start).await;

                Ok::<_, laravel::Error>(response.status().as_u16())
            })
            .await?;
            statuses.sort();

            Ok::<_, laravel::Error>(statuses)
        };

        let mut expected = vec![200; AT_ONCE - 1];
        expected.push(201);
        assert_eq!(start_at_once().await?, expected);

        // Over, and started again by all of them at once.
        app.post(format!("{url}/completion")).token(&token).await.assert_ok();
        assert_eq!(start_at_once().await?, [200; AT_ONCE]);
        assert_eq!(MaintenanceWindow::query().count().await?, 1);
        assert_eq!(
            LogEntry::query()
                .filter(LogEntry::event.eq("maintenance.started"))
                .count()
                .await?,
            2
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn new_names_used_at_once_are_made_once_whatever_their_case(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("same_names", async |app| {
        let token = token().await?;

        let answers = task::map(0..AT_ONCE, AT_ONCE, async |index| {
            let write = |name: &str| if index % 2 == 0 { name.to_uppercase() } else { name.to_lowercase() };
            let response = app
                .post("/api/v1/monitors")
                .token(&token)
                .json(json!({
                    "name": format!("Site {index}"),
                    "probe": { "type": "ping", "host": "example.com" },
                    // In another order each time, so nobody can wait for somebody who waits for them...
                    "tags": if index % 3 == 0 {
                        json!([{ "name": write("shop"), "color": "orange" }, { "name": write("client"), "color": "blue" }])
                    } else {
                        json!([{ "name": write("client"), "color": "cyan" }, { "name": write("shop"), "color": "pink" }])
                    },
                    "group": write("webshops"),
                    "environment": write("production"),
                }))
                .await;

            Ok::<_, laravel::Error>((response.status().as_u16(), response.text()))
        })
        .await?;

        assert!(answers.iter().all(|(status, _)| *status == 201), "{answers:?}");
        assert_eq!(Monitor::query().count().await?, AT_ONCE as u64);
        assert_eq!(Tag::query().count().await?, 2);
        assert_eq!(MonitorGroup::query().count().await?, 1);
        assert_eq!(
            MonitorEnvironment::query()
                .filter(MonitorEnvironment::name.like("production"))
                .count()
                .await?,
            1
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn updates_at_once_do_not_undo_each_other(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("same_monitor", async |app| {
        let token = token().await?;
        let monitor = Monitor::factory().create().await?;
        let url = format!("/api/v1/monitors/{}", monitor.id);
        let changes = [
            json!({ "name": "Shop" }),
            json!({ "interval_seconds": 120 }),
            json!({ "retries": 4 }),
            json!({ "reminder_minutes": 30 }),
            json!({ "group": "Webshops" }),
            json!({ "paused": true }),
        ];

        task::map(changes, AT_ONCE, async |change| {
            app.patch(&url).token(&token).json(&change).await.assert_ok();

            Ok::<_, laravel::Error>(())
        })
        .await?;

        app.get(&url)
            .token(&token)
            .await
            .assert_json_path("name", "Shop")
            .assert_json_path("interval_seconds", 120)
            .assert_json_path("retries", 4)
            .assert_json_path("reminder_minutes", 30)
            .assert_json_path("group.name", "Webshops")
            .assert_json_path("paused", true);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_new_tag_does_not_get_in_the_way_of_a_name_being_changed(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("tag_and_rename", async |app| {
        let token = token().await?;
        let monitor = Monitor::factory().create().await?;
        let group = MonitorGroup::factory().create().await?;

        let save = async {
            app.patch(format!("/api/v1/monitors/{}", monitor.id))
                .token(&token)
                .json(json!({ "group": group.name, "tags": [{ "name": "new" }] }))
                .await
                .assert_ok();

            Ok(())
        };
        // What renaming the group does, held up until the monitor waits for its turn to make a tag.
        let rename = db::transaction(async |_| {
            names::lock().await?;

            // The locks of every database on the server are listed, those of the tests beside this one too...
            loop {
                let waiting = db::query!(
                    "SELECT 1 FROM pg_locks JOIN pg_database ON pg_database.oid = pg_locks.database
                     WHERE locktype = 'advisory' AND NOT granted AND datname = current_database()"
                )
                .select()
                .await?;
                if !waiting.is_empty() {
                    break;
                }
                task::sleep(10.milliseconds()).await;
            }

            let id = group.id;
            db::query!("UPDATE monitor_groups SET name = 'Renamed' WHERE id = {id}")
                .update()
                .await
        });
        let ((), renamed) = task::try_join!(save, rename)?;

        assert_eq!(renamed, 1);
        assert_eq!(Monitor::find_or_fail(monitor.id).await?.group_id, Some(group.id));

        Ok(())
    })
    .await
}

/// Until someone else waits for this transaction.
async fn someone_waits() -> laravel::Result<()> {
    loop {
        let waiting =
            db::query!("SELECT 1 FROM pg_locks WHERE NOT granted AND pg_backend_pid() = ANY(pg_blocking_pids(pid))")
                .select()
                .await?;
        if !waiting.is_empty() {
            return Ok(());
        }
        task::sleep(10.milliseconds()).await;
    }
}

/// For the one that comes second, so the other holds what it changes by then.
async fn a_moment() {
    task::sleep(300.milliseconds()).await;
}

async fn seen(group: &MonitorGroup) -> laravel::Result<String> {
    Ok(Holdings::of(group).await?.fingerprint())
}

#[laravel::test]
async fn a_channel_or_window_someone_starts_to_use_is_not_deleted_with_a_group(
    _app: Application,
) -> laravel::Result<()> {
    on_a_database_of_its_own("offboarding_shares", async |_| {
        let group = MonitorGroup::factory().create().await?;
        let own = create!(Monitor::factory() { group_id: group.id, alert_all_channels: false }).await?;
        let other = create!(Monitor::factory() { alert_all_channels: false }).await?;
        let channel = NotificationChannel::factory().create().await?;
        own.notification_channels().attach(&channel).await?;
        let window = MaintenanceWindow::factory().create().await?;
        window.monitors().attach(&own).await?;
        offboarding::start(&group, &seen(&group).await?, false).await?;

        for starts_with_channel in [true, false] {
            let before = seen(&group).await?;
            let finish = async {
                a_moment().await;
                Ok(offboarding::finish(group.clone(), &before).await.is_err())
            };
            let share = db::transaction(async |_| {
                if starts_with_channel {
                    other.notification_channels().attach(&channel).await?;
                } else {
                    window.monitors().attach(&other).await?;
                }

                someone_waits().await
            });
            let (is_refused, ()) = task::try_join!(finish, share)?;

            assert!(is_refused);
            assert_eq!(other.notification_channels().count().await?, 1);
        }
        assert_eq!(window.monitors().count().await?, 2);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn taking_back_waits_for_whoever_is_changing_a_monitor(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("offboarding_take_back", async |_| {
        let group = MonitorGroup::factory().create().await?;
        let chosen = create!(Monitor::factory() { group_id: group.id }).await?;
        let other = create!(Monitor::factory() { group_id: group.id }).await?;
        offboarding::start(&group, &seen(&group).await?, false).await?;

        // Someone resumes it and pauses it again for a reason of their own...
        let choose = db::transaction(async |_| {
            monitors::resume(&[chosen.id]).await?;
            update!(Monitor::query().filter(Monitor::id.eq(chosen.id)) { paused: true }).await?;

            someone_waits().await
        });
        let take_back = async {
            a_moment().await;
            offboarding::take_back(&group).await
        };
        let ((), restored) = task::try_join!(choose, take_back)?;

        assert_eq!(restored, (1, 0));
        assert!(Monitor::find_or_fail(chosen.id).await?.paused);
        assert!(!Monitor::find_or_fail(other.id).await?.paused);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_group_is_not_deleted_while_its_offboarding_starts(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("offboarding_delete", async |app| {
        let token = token().await?;
        let group = MonitorGroup::factory().create().await?;
        create!(Monitor::factory() { group_id: group.id }).await?;
        let before = seen(&group).await?;

        let start = db::transaction(async |_| {
            offboarding::start(&group, &before, false).await?;

            someone_waits().await
        });
        let delete = async {
            a_moment().await;
            app.delete(format!("/api/v1/groups/{}", group.id))
                .token(&token)
                .await
                .assert_status(409);

            Ok(())
        };
        task::try_join!(start, delete)?;

        assert!(offboarding::of(&group).await?.is_some());

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_key_that_something_else_uses_up_meanwhile_is_a_conflict(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("key_race", async |app| {
        let token = token().await?;
        let member = Monitor::factory().create().await?;

        // One that does not reserve the key, as a configuration does not...
        macro_rules! race {
            ($path:literal, $model:ident, $body:expr) => {
                for (index, way) in ["post", "put", "patch"].into_iter().enumerate() {
                    let key = format!("shop-{index}");
                    let mut body = $body;
                    let mine = $model::factory().create().await?;
                    let url = match way {
                        "post" => $path.to_owned(),
                        "put" => format!("{}/by-key/{key}", $path),
                        _ => format!("{}/{}", $path, mine.id),
                    };
                    body["key"] = json!(key);
                    let request = async {
                        a_moment().await;
                        let request = match way {
                            "post" => app.post(&url),
                            // Only monitors know PATCH, the others take all of it again...
                            "patch" if $path.ends_with("monitors") => app.patch(&url),
                            _ => app.put(&url),
                        };

                        Ok(request.token(&token).json(&body).await)
                    };
                    let other = db::transaction(async |_| {
                        let record = create!($model::factory() { key: key.clone() }).await?;
                        someone_waits().await?;

                        Ok(record)
                    });
                    let (answer, record) = task::try_join!(request, other)?;

                    assert_eq!(answer.status().as_u16(), 409, "{way} {}: {}", $path, answer.text());
                    answer.assert_json_path("id", record.id);
                }
            };
        }
        let role = json!({ "kind": "other", "monitors": [{ "id": member.id }] });
        race!(
            "/api/v1/monitors",
            Monitor,
            json!({ "name": "Shop", "probe": { "type": "ping", "host": "example.com" } })
        );
        race!(
            "/api/v1/services",
            Service,
            json!({ "name": "Shop", "roles": [role] })
        );
        race!(
            "/api/v1/status-pages",
            StatusPage,
            json!({ "name": "Shop", "slug": "shop" })
        );
        race!(
            "/api/v1/notification-channels",
            NotificationChannel,
            json!({ "name": "Ops", "kind": "email", "to": "ops@example.com" })
        );
        race!(
            "/api/v1/maintenance-windows",
            MaintenanceWindow,
            json!({ "title": "Move", "starts_at": "2030-01-01T10:00:00Z", "ends_at": "2030-01-01T11:00:00Z", "all_monitors": true })
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn finishing_maintenance_takes_the_monitors_before_the_window(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("maintenance_order", async |_| {
        let monitor = create!(Monitor::factory() { next_check_at: laravel::now() + 1.hours() }).await?;
        let window = create!(MaintenanceWindow::factory() {
            starts_at: laravel::now() - 1.hours(),
            ends_at: laravel::now() + 1.hours(),
        })
        .await?;
        window.monitors().attach(&monitor).await?;

        let finish = async {
            a_moment().await;
            maintenance::finish(window.clone()).await
        };
        let change = db::transaction(async |_| {
            identity::hold::<Monitor>(monitor.id).await?;
            someone_waits().await?;

            identity::hold::<MaintenanceWindow>(window.id).await
        });
        let (finished, ()) = task::try_join!(finish, change)?;

        assert!(!finished.is_unchanged());

        Ok(())
    })
    .await
}

fn configuration(monitors: Value) -> Value {
    json!({ "version": 1, "managed_by": { "tool": "uppy" }, "monitors": monitors })
}

fn shop(seconds: i32) -> Value {
    json!({
        "key": "shop",
        "name": "Shop",
        "interval_seconds": seconds,
        "group": "Shops",
        "tags": ["web"],
        "probe": { "type": "ping", "host": "example.com" },
    })
}

#[laravel::test]
async fn a_configuration_that_is_applied_twice_at_once_is_carried_out_once(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_twice", async |app| {
        let token = token().await?;
        let answers = task::map(0..AT_ONCE, AT_ONCE, async |_| {
            let answer = app
                .post("/api/v1/apply")
                .token(&token)
                .json(configuration(json!([shop(60)])))
                .await;

            Ok::<_, laravel::Error>(answer.assert_ok().json()["changed"] == true)
        })
        .await?;

        assert_eq!(answers.iter().filter(|changed| **changed).count(), 1);
        assert_eq!(Monitor::query().count().await?, 1);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn configurations_that_name_the_same_new_labels_make_them_once(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_scopes", async |app| {
        let token = token().await?;
        task::map(0..AT_ONCE, AT_ONCE, async |index| {
            let mut monitor = shop(60);
            monitor["key"] = json!(format!("shop-{index}"));
            let mut document = configuration(json!([monitor]));
            document["managed_by"]["scope"] = json!(format!("scope-{index}"));
            app.post("/api/v1/apply").token(&token).json(document).await.assert_ok();

            Ok::<_, laravel::Error>(())
        })
        .await?;

        assert_eq!(Monitor::query().count().await?, AT_ONCE as u64);
        assert_eq!(MonitorGroup::query().count().await?, 1);
        assert_eq!(Tag::query().count().await?, 1);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn applying_a_configuration_waits_for_a_check_and_keeps_what_it_found(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_check", async |app| {
        let token = token().await?;
        let apply = async |seconds: i32| {
            let document = configuration(json!([shop(seconds)]));
            app.post("/api/v1/apply").token(&token).json(document).await
        };
        apply(60).await.assert_ok();
        let monitor = Monitor::query().first_or_fail().await?;

        let check = db::transaction(async |_| {
            monitors::record(monitor.clone(), Outcome::up(Some(12), None)).await?;
            someone_waits().await
        });
        let change = async {
            a_moment().await;
            Ok(apply(300).await)
        };
        let ((), answer) = task::try_join!(check, change)?;

        assert_eq!(answer.assert_ok().json()["changed"], true);
        let monitor = Monitor::find_or_fail(monitor.id).await?;
        assert_eq!((monitor.status, monitor.interval_seconds), (MonitorStatus::Up, 300));

        Ok(())
    })
    .await
}

#[laravel::test]
async fn applying_compares_again_with_what_someone_just_saved(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_save", async |app| {
        let token = token().await?;
        let apply = async |seconds: i32| {
            let document = configuration(json!([shop(seconds)]));
            app.post("/api/v1/apply").token(&token).json(document).await
        };
        apply(60).await.assert_ok();
        let monitor = Monitor::query().first_or_fail().await?;

        // By the time it gets its turn there is nothing left to change...
        let save = db::transaction(async |_| {
            update!(Monitor::query().filter(Monitor::id.eq(monitor.id)) { interval_seconds: 300 }).await?;
            someone_waits().await
        });
        let change = async {
            a_moment().await;
            Ok(apply(300).await)
        };
        let ((), answer) = task::try_join!(save, change)?;

        assert_eq!(answer.assert_ok().json()["changed"], false);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_key_that_is_lost_halfway_undoes_the_whole_configuration(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_key_race", async |app| {
        let token = token().await?;
        let mut other = shop(60);
        other["key"] = json!("another");
        let apply = async {
            a_moment().await;
            let document = configuration(json!([other, shop(60)]));
            Ok(app.post("/api/v1/apply").token(&token).json(document).await)
        };
        let take = db::transaction(async |_| {
            create!(Monitor::factory() { key: "shop" }).await?;
            someone_waits().await
        });
        let (answer, ()) = task::try_join!(apply, take)?;

        answer.assert_status(409).assert_json_path("code", "key_taken");
        assert_eq!(Monitor::query().count().await?, 1);
        assert_eq!(MonitorGroup::query().count().await?, 0);
        assert_eq!(LogEntry::query().count().await?, 0);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn a_configuration_that_stays_busy_can_be_tried_again_later(_app: Application) -> laravel::Result<()> {
    on_a_database_of_its_own("apply_busy", async |app| {
        let token = token().await?;
        let other = db::transaction(async |_| {
            db::query!("SELECT pg_advisory_xact_lock(hashtextextended('apply:uppy/', 0))::text")
                .select()
                .await?;
            task::sleep(6.seconds()).await;

            Ok(())
        });
        let apply = async {
            a_moment().await;
            let document = configuration(json!([shop(60)]));
            Ok(app.post("/api/v1/apply").token(&token).json(document).await)
        };
        let (answer, ()) = task::try_join!(apply, other)?;

        answer
            .assert_status(409)
            .assert_json_path("code", "apply_in_progress")
            .assert_header("Retry-After", "5");

        Ok(())
    })
    .await
}
