use app::jobs::CheckMonitor;
use app::models::{
    CheckResult, HttpAuth, HttpHeader, HttpMethod, HttpProbe, JsonAssertion, JsonOperator, Monitor, MonitorStatus,
    Probe, StatusRange,
};
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn http(probe: HttpProbe) -> Probe {
    Probe::Http(HttpProbe {
        url: "https://example.com/health".into(),
        ..probe
    })
}

fn http_json(path: &str, equals: &str) -> Probe {
    http_json_compared(path, JsonOperator::Equals, equals)
}

fn http_json_compared(path: &str, operator: JsonOperator, value: &str) -> Probe {
    http(HttpProbe {
        json: Some(JsonAssertion {
            path: path.into(),
            operator,
            value: value.into(),
        }),
        ..HttpProbe::default()
    })
}

async fn check(app: &Application, monitor: &Monitor) -> laravel::Result<Monitor> {
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    Monitor::find_or_fail(monitor.id).await
}

async fn latest_result(monitor: &Monitor) -> laravel::Result<CheckResult> {
    monitor
        .check_results()
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .first_or_fail()
        .await
}

#[laravel::test]
async fn a_successful_response_marks_the_monitor_up(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", "OK");
    let monitor = Monitor::factory().create().await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Up);
    assert!(monitor.last_checked_at.is_some());
    assert!(monitor.status_changed_at.is_some());

    let result = latest_result(&monitor).await?;
    assert!(result.up);
    assert!(result.response_time_ms.is_some());

    Ok(())
}

#[laravel::test]
async fn an_error_status_marks_the_monitor_down(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", 503);
    let monitor = Monitor::factory().create().await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(monitor.consecutive_failures, 1);

    let result = latest_result(&monitor).await?;
    assert!(!result.up);
    assert!(result.message.is_some_and(|message| message.contains("503")));

    Ok(())
}

#[laravel::test]
async fn an_expected_status_overrides_the_success_range(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", 401);
    let monitor = Monitor::factory()
        .probing(http(HttpProbe {
            accepted_statuses: vec!["401".parse().unwrap()],
            ..HttpProbe::default()
        }))
        .create()
        .await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);

    Ok(())
}

#[laravel::test]
async fn a_missing_keyword_marks_the_monitor_down(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", "maintenance");
    let monitor = Monitor::factory()
        .probing(http(HttpProbe {
            keyword: Some("healthy".into()),
            ..HttpProbe::default()
        }))
        .create()
        .await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn a_matching_json_value_marks_the_monitor_up(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "example.com/health",
        json!({ "services": { "database": { "status": "ok", "replicas": 3 } } }),
    );
    let text = Monitor::factory()
        .probing(http_json("services.database.status", "ok"))
        .create()
        .await?;
    let number = Monitor::factory()
        .probing(http_json("services.database.replicas", "3"))
        .create()
        .await?;

    assert_eq!(check(&app, &text).await?.status, MonitorStatus::Up);
    assert_eq!(check(&app, &number).await?.status, MonitorStatus::Up);

    Ok(())
}

#[laravel::test]
async fn a_different_json_value_marks_the_monitor_down(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", json!({ "status": "degraded" }));
    let monitor = Monitor::factory().probing(http_json("status", "ok")).create().await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert!(
        latest_result(&monitor)
            .await?
            .message
            .is_some_and(|message| message.contains("degraded"))
    );

    Ok(())
}

#[laravel::test]
async fn a_missing_json_path_marks_the_monitor_down(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", "not json");
    let monitor = Monitor::factory().probing(http_json("status", "ok")).create().await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn an_unreachable_host_marks_the_monitor_down(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/*", client::failed_connection());
    let monitor = Monitor::factory().create().await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn retries_delay_the_down_status(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", 500);
    let monitor = create!(Monitor::factory() { retries: 2, status: MonitorStatus::Up }).await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);
    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);

    let monitor = check(&app, &monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(monitor.consecutive_failures, 3);

    Ok(())
}

#[laravel::test]
async fn a_recovery_resets_the_failure_count(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", "OK");
    let monitor = create!(Monitor::factory() {
        status: MonitorStatus::Down,
        consecutive_failures: 4,
    })
    .await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Up);
    assert_eq!(monitor.consecutive_failures, 0);

    Ok(())
}

#[laravel::test]
async fn an_open_port_marks_a_tcp_monitor_up(app: Application) -> laravel::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let monitor = Monitor::factory()
        .probing(Probe::Tcp {
            host: "127.0.0.1".into(),
            port,
        })
        .create()
        .await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);

    drop(listener);
    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

/// A fake never redirects, so this one asks a real server.
#[laravel::test]
async fn a_monitor_that_follows_no_redirects_sees_the_redirect_itself(app: Application) -> laravel::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.read(&mut [0; 1024]).await;
            let _ = stream
                .write_all(b"HTTP/1.1 301 Moved Permanently\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let monitor = Monitor::factory()
        .probing(Probe::Http(HttpProbe {
            url,
            max_redirects: Some(0),
            accepted_statuses: vec![StatusRange { from: 301, to: 301 }],
            ..HttpProbe::default()
        }))
        .create()
        .await?;

    let monitor = check(&app, &monitor).await?;
    server.abort();

    let result = latest_result(&monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Up, "{:?}", result.message);

    Ok(())
}

#[laravel::test]
async fn a_silent_push_monitor_is_marked_down(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn paused_monitors_are_not_checked(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let monitor = Monitor::factory().paused().create().await?;

    assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Pending);
    http.assert_sent_count(0);

    Ok(())
}

#[laravel::test]
async fn status_ranges_decide_which_responses_count_as_up(app: Application) -> laravel::Result<()> {
    let probe = http(HttpProbe {
        accepted_statuses: vec!["200-299".parse().unwrap(), "401".parse().unwrap()],
        ..HttpProbe::default()
    });
    let monitor = Monitor::factory().probing(probe).create().await?;

    for (status, expected) in [
        (204, MonitorStatus::Up),
        (401, MonitorStatus::Up),
        (403, MonitorStatus::Down),
    ] {
        let _http = client::fake().with("example.com/health", status);

        assert_eq!(check(&app, &monitor).await?.status, expected, "status {status}");
    }

    Ok(())
}

#[laravel::test]
async fn the_request_carries_the_method_body_headers_and_credentials(app: Application) -> laravel::Result<()> {
    let http_fake = client::fake();
    let basic = http(HttpProbe {
        method: HttpMethod::Post,
        body: Some(r#"{"ping":true}"#.into()),
        headers: vec![HttpHeader {
            name: "X-Tenant".into(),
            value: Some("acme".into()),
        }],
        auth: Some(HttpAuth::Basic {
            username: "uptime".into(),
            password: Some("secret".into()),
        }),
        ..HttpProbe::default()
    });
    let bearer = http(HttpProbe {
        method: HttpMethod::Head,
        auth: Some(HttpAuth::Bearer {
            token: Some("t0ken".into()),
        }),
        ..HttpProbe::default()
    });

    check(&app, &Monitor::factory().probing(basic).create().await?).await?;
    check(&app, &Monitor::factory().probing(bearer).create().await?).await?;

    http_fake.assert_sent(|request| {
        request.method() == "POST"
            && request.data()["ping"] == true
            && request.has_header("x-tenant", "acme")
            && request.has_header("content-type", "application/json")
            && request.has_header("authorization", "Basic dXB0aW1lOnNlY3JldA==")
    });
    http_fake.assert_sent(|request| request.method() == "HEAD" && request.has_header("authorization", "Bearer t0ken"));

    Ok(())
}

#[laravel::test]
async fn a_failure_with_retries_left_is_checked_again_after_the_retry_interval(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let _http = client::fake().with("example.com/health", 503);
    let monitor = create!(Monitor::factory() {
        status: MonitorStatus::Up,
        retries: 1,
        retry_interval_seconds: Some(20),
        next_check_at: laravel::now().plus(5.minutes()),
    })
    .await?;

    let monitor = check(&app, &monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Up);
    assert_eq!(
        monitor.next_check_at.as_second(),
        laravel::now().plus(20.seconds()).timestamp().as_second()
    );

    // Once the retries are used up the monitor is down and its schedule is left alone...
    app.travel(20.seconds());
    let monitor = check(&app, &monitor).await?;
    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(
        monitor.next_check_at.as_second(),
        laravel::now().timestamp().as_second()
    );

    Ok(())
}

#[laravel::test]
async fn a_keyword_that_must_be_absent_marks_the_monitor_down_when_found(app: Application) -> laravel::Result<()> {
    let probe = http(HttpProbe {
        keyword: Some("error".into()),
        keyword_absent: true,
        ..HttpProbe::default()
    });
    let monitor = Monitor::factory().probing(probe).create().await?;

    {
        let _http = client::fake().with("example.com/health", "all good");
        assert_eq!(check(&app, &monitor).await?.status, MonitorStatus::Up);
    }

    let _http = client::fake().with("example.com/health", "fatal error");
    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(
        latest_result(&monitor).await?.message.as_deref(),
        Some("Keyword \"error\" found")
    );

    Ok(())
}

#[laravel::test]
async fn json_values_are_compared_with_the_chosen_operator(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "example.com/health",
        json!({ "status": "degraded", "version": "v2.4.1", "queue": { "depth": 120 } }),
    );

    for (path, operator, value, expected) in [
        ("status", JsonOperator::NotEquals, "down", MonitorStatus::Up),
        ("status", JsonOperator::NotEquals, "degraded", MonitorStatus::Down),
        ("version", JsonOperator::Contains, "v2.", MonitorStatus::Up),
        ("version", JsonOperator::Contains, "v3.", MonitorStatus::Down),
        ("queue.depth", JsonOperator::LessThan, "500", MonitorStatus::Up),
        ("queue.depth", JsonOperator::LessThan, "100", MonitorStatus::Down),
        ("queue.depth", JsonOperator::GreaterThan, "100.5", MonitorStatus::Up),
        ("status", JsonOperator::GreaterThan, "1", MonitorStatus::Down),
    ] {
        let monitor = Monitor::factory()
            .probing(http_json_compared(path, operator, value))
            .create()
            .await?;

        assert_eq!(
            check(&app, &monitor).await?.status,
            expected,
            "{path} {operator:?} {value}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_failed_http_check_keeps_what_came_back(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "example.com/health",
        client::response().body("upstream connect error").status(503),
    );
    let monitor = Monitor::factory().create().await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(
        latest_result(&monitor).await?.response.as_deref(),
        Some("HTTP 503 Service Unavailable\n\nupstream connect error")
    );

    Ok(())
}

#[laravel::test]
async fn a_long_response_is_cut_short_and_a_passing_check_keeps_none(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory()
        .probing(http(HttpProbe {
            keyword: Some("healthy".into()),
            ..HttpProbe::default()
        }))
        .create()
        .await?;

    {
        let _http = client::fake().with("example.com/health", "é".repeat(5000));
        let saved = latest_result(&check(&app, &monitor).await?).await?.response.unwrap();

        assert!(saved.ends_with("é…"));
        assert_eq!(saved.chars().filter(|&letter| letter == 'é').count(), 4000);
    }

    let _http = client::fake().with("example.com/health", "healthy");

    assert_eq!(latest_result(&check(&app, &monitor).await?).await?.response, None);

    Ok(())
}

#[laravel::test]
async fn an_inverted_monitor_is_up_while_its_target_fails(app: Application) -> laravel::Result<()> {
    let monitor = create!(Monitor::factory() { inverted: true }).await?;

    {
        let _http = client::fake().with("example.com/*", client::failed_connection());
        let monitor = check(&app, &monitor).await?;

        assert_eq!(monitor.status, MonitorStatus::Up);
        assert!(latest_result(&monitor).await?.up);
    }

    let _http = client::fake().with("example.com/health", "OK");
    let monitor = check(&app, &monitor).await?;

    assert_eq!(monitor.status, MonitorStatus::Down);
    assert_eq!(
        latest_result(&monitor).await?.message.as_deref(),
        Some("Expected the check to fail, but it passed: 200 OK")
    );

    Ok(())
}

#[laravel::test]
async fn an_http_check_keeps_the_status_it_got_back(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", 503);
    let monitor = Monitor::factory().create().await?;

    let monitor = check(&app, &monitor).await?;

    assert_eq!(latest_result(&monitor).await?.status_code, Some(503));

    Ok(())
}

#[laravel::test]
async fn a_check_within_the_slow_threshold_clears_the_degraded_state(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("example.com/health", "OK");
    let monitor = create!(Monitor::factory() {
        degraded_after_ms: 60_000,
        degraded: true,
    })
    .await?;

    let monitor = check(&app, &monitor).await?;

    assert!(!monitor.degraded);
    assert!(!latest_result(&monitor).await?.degraded);

    Ok(())
}
