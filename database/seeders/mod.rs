use laravel::db::{self, seeder};
use laravel::model::{create, row};
use laravel::prelude::*;

use crate::actions::{environments, groups, rollups};
use crate::models::{
    AlertDelivery, ChannelKind, CheckResult, DeliveryKind, DeliveryStatus, DnsRecordType, HttpProbe, Incident, Monitor,
    MonitorStatus, Probe, StatusPage, User,
};

#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    create!(User::factory() {
        name: "Test User",
        email: "test@example.com",
    })
    .await?;

    Ok(())
}

const HISTORY_DAYS: i64 = 30;

/// Monitors with a month of history that the engine keeps checking from then on: `laravel db:seed demo`.
/// Running it again replaces the demo monitors and the demo status page with a fresh set.
#[seeder(without_events)]
pub async fn demo() -> laravel::Result<()> {
    clear_demo().await?;

    let http = |url: &str| {
        Probe::Http(HttpProbe {
            url: url.into(),
            ..HttpProbe::default()
        })
    };

    // Every target is real, so live checks carry the seeded history on; `.invalid` never resolves and keeps
    // the Checkout outage going.
    let storefront = groups::resolve(Some("Storefront")).await?;
    let platform = groups::resolve(Some("Platform")).await?;
    let production = environments::resolve(Some("Production")).await?;
    let staging = environments::resolve(Some("Staging")).await?;

    let monitors = [
        ("Marketing site", http("https://example.com"), 180, Outage::None),
        ("API", http("https://example.org"), 90, Outage::Between(840, 815)),
        (
            "Postgres",
            Probe::Tcp {
                host: "127.0.0.1".into(),
                port: 5432,
            },
            4,
            Outage::None,
        ),
        (
            "DNS",
            Probe::Dns {
                hostname: "example.com".into(),
                record_type: DnsRecordType::A,
                expected: None,
            },
            22,
            Outage::Flaky,
        ),
        (
            "Certificate",
            Probe::Certificate {
                host: "example.com".into(),
                port: 443,
                min_days_remaining: 14,
            },
            140,
            Outage::None,
        ),
        (
            "Checkout",
            http("https://checkout.example.invalid"),
            320,
            Outage::Between(95, 0),
        ),
    ];

    let page = create!(StatusPage::factory() {
        name: "Example status",
        slug: "demo",
        description: "Live status of the example services.",
    })
    .await?;

    for (seed, (name, probe, base_ms, outage)) in (0..).zip(monitors) {
        let group = match name {
            "Marketing site" | "Certificate" | "Checkout" => storefront,
            _ => platform,
        };
        let status = if outage.is_down(0) {
            MonitorStatus::Down
        } else {
            MonitorStatus::Up
        };
        let monitor = create!(Monitor::factory() {
            name,
            probe,
            status,
            last_checked_at: laravel::now(),
            // Uptime is measured from a monitor's creation, so it has to be as old as its history.
            created_at: laravel::now().minus(HISTORY_DAYS.days()),
            group_id: group,
            environment_id: production,
        })
        .await?;

        seed_history(&monitor, seed, base_ms, outage).await?;
        seed_incident(&monitor, outage).await?;
        page.monitors().attach(&monitor).await?;
    }

    create!(Monitor::factory().push() {
        name: "Nightly backup",
        next_check_at: never(),
        environment_id: production,
    })
    .await?;
    create!(Monitor::factory().paused() {
        name: "Staging",
        group_id: storefront,
        environment_id: staging,
    })
    .await?;

    // The history went in bulk, past the per-check rollup, so status pages need it rolled up.
    rollups::rebuild(laravel::now().minus(HISTORY_DAYS.days()).date()).await?;

    Ok(())
}

const DEMO_MONITORS: [&str; 8] = [
    "Marketing site",
    "API",
    "Postgres",
    "DNS",
    "Certificate",
    "Checkout",
    "Nightly backup",
    "Staging",
];

async fn clear_demo() -> laravel::Result<()> {
    for name in DEMO_MONITORS {
        db::query!("DELETE FROM monitors WHERE name = {name}").delete().await?;
    }
    db::query!("DELETE FROM status_pages WHERE slug = 'demo'")
        .delete()
        .await?;

    Ok(())
}

// No heartbeat ever arrives for the demo push monitor, so its deadline sits far enough out to keep it waiting...
fn never() -> laravel::time::ZonedDateTime {
    laravel::now().plus(10.years())
}

#[derive(Clone, Copy)]
enum Outage {
    None,
    /// Down from the first to the second number of minutes ago.
    Between(i64, i64),
    Flaky,
}

impl Outage {
    fn is_down(self, minutes_ago: i64) -> bool {
        match self {
            Outage::None => false,
            Outage::Between(from, until) => (until..=from).contains(&minutes_ago),
            // A failed check every eight hours or so, on one day in six, so most days stay clean.
            Outage::Flaky => minutes_ago % 97 == 13 && (minutes_ago / (24 * 60)) % 6 == 0,
        }
    }
}

async fn seed_incident(monitor: &Monitor, outage: Outage) -> laravel::Result<()> {
    let Outage::Between(from, until) = outage else {
        return Ok(());
    };

    let now = laravel::now();
    let resolved_at = (until > 0).then(|| now.minus(until.minutes()));

    let incident = create!(Incident {
        monitor,
        cause: "Connection timed out",
        started_at: now.minus(from.minutes()),
        resolved_at,
    })
    .await?;

    // The alerts a real outage would have sent: one when it began, and one on recovery or a reminder since.
    let follow_up = if until > 0 {
        ("monitor.up", until)
    } else {
        ("monitor.still_down", from / 2)
    };

    for (event, minutes_ago) in [("monitor.down", from), follow_up] {
        let kind = match event {
            "monitor.down" => DeliveryKind::Alert,
            "monitor.up" => DeliveryKind::Recovery,
            _ => DeliveryKind::Reminder,
        };

        for (channel_name, channel_kind) in [("Ops email", ChannelKind::Email), ("#alerts", ChannelKind::Slack)] {
            create!(AlertDelivery {
                incident_id: incident.id,
                channel_name,
                channel_kind,
                event,
                kind,
                status: DeliveryStatus::Sent,
                created_at: now.minus(minutes_ago.minutes()).plus(4.seconds()),
            })
            .await?;
        }
    }

    Ok(())
}

async fn seed_history(monitor: &Monitor, seed: i64, base_ms: i32, outage: Outage) -> laravel::Result<()> {
    let now = laravel::now();
    let minutes: Vec<i64> = (0..HISTORY_DAYS * 24 * 60).step_by(5).collect();
    let is_http = matches!(&*monitor.probe, Probe::Http(_));

    for chunk in minutes.chunks(500) {
        let rows = chunk.iter().map(|&minutes_ago| {
            let up = !outage.is_down(minutes_ago);
            let jitter = ((minutes_ago * 7919 + seed * 31) % 40) as i32;

            // Only an HTTP check knows its status and how reaching the host went.
            let http = (is_http && up).then_some(jitter);

            row!(CheckResult {
                monitor_id: monitor.id,
                up,
                response_time_ms: up.then_some(base_ms + jitter),
                message: match (up, is_http) {
                    (false, _) => Some("Connection timed out".to_string()),
                    (true, true) => Some("200 OK".to_string()),
                    (true, false) => None,
                },
                status_code: http.map(|_| 200),
                dns_ms: http.map(|jitter| 4 + jitter % 9),
                connect_ms: http.map(|jitter| 18 + jitter % 14),
                tls_ms: http.map(|jitter| 32 + jitter % 21),
                checked_at: now.minus(minutes_ago.minutes()),
            })
        });

        CheckResult::insert(rows).await?;
    }

    Ok(())
}
