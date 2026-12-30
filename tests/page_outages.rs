use app::actions::probes::Outcome;
use app::actions::{installation, maintenance, monitors, page_outages, service_incidents, services};
use app::automations::catalog::NodeKind;
use app::automations::matching;
use app::automations::{flows, runtime};
use app::mail::PageNews;
use app::models::{
    Flow, FlowRun, FlowRunStep, Impact, Label, LogEntry, MailSettings, MaintenanceWindow, Monitor, MonitorStatus,
    NotificationChannel, PageMailDelivery, PageOutage, PageOutageItem, PageService, PageSubscriber, RecordedEvent,
    Requirement, RunMode, Selector, Service, ServiceDependency, ServiceRole, ServiceRoleMember, StatusPage, StepStatus,
    Tag,
};
use laravel::mail::{self, MailFake, Mailable};
use laravel::model::{create, update};
use laravel::testing::prelude::*;

/// A page that emails outages by itself, with one subscriber.
async fn automatic_page(slug: &str) -> laravel::Result<StatusPage> {
    if !MailSettings::query().exists().await? {
        MailSettings::factory().create().await?;
    }
    let page = create!(StatusPage::factory() {
        name: "Acme",
        slug,
        subscriptions_enabled: true,
        outage_mails_enabled: true,
    })
    .await?;
    create!(PageSubscriber::factory() { status_page_id: page.id, email: "ann@example.com" }).await?;

    Ok(page)
}

/// A monitor that goes down on its first failure, on the page.
async fn shown_monitor(page: &StatusPage, name: &str) -> laravel::Result<Monitor> {
    let monitor = monitor(name).await?;
    page.monitors().attach(&monitor).await?;

    Ok(monitor)
}

async fn monitor(name: &str) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name, status: MonitorStatus::Up, retries: 0 }).await
}

async fn service(name: &str, monitor: &Monitor) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name }).await?;
    let role = create!(ServiceRole::factory() {
        service_id: service.id,
        name: "Primary",
        impact: Impact::Critical,
        requirement: Requirement::All,
    })
    .await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;
    service_incidents::sync().await?;

    Ok(service)
}

async fn show(page: &StatusPage, service: &Service, public_name: &str) -> laravel::Result<()> {
    create!(PageService {
        status_page_id: page.id,
        service_id: service.id,
        public_name: Some(public_name),
        position: 0,
    })
    .await?;

    Ok(())
}

async fn needs(service: &Service, other: &Service) -> laravel::Result<()> {
    create!(ServiceDependency {
        service_id: service.id,
        depends_on_service_id: other.id,
        impact: Impact::Critical,
    })
    .await?;

    Ok(())
}

async fn fail(monitor: &Monitor) -> laravel::Result<()> {
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    monitors::record(monitor, Outcome::down("Connection to db-7.internal refused")).await?;

    Ok(())
}

async fn pass(monitor: &Monitor) -> laravel::Result<()> {
    monitors::record(Monitor::find_or_fail(monitor.id).await?, Outcome::up(None, None)).await?;

    Ok(())
}

/// Lets time go by as the scheduler would: every minute the waiting flows and the outages are looked at.
async fn minutes(app: &Application, minutes: u32) -> laravel::Result<()> {
    for _ in 0..minutes {
        app.travel(1.minutes());
        app.command("workflow:recover").await.assert_successful();
        page_outages::settle().await?;
    }

    Ok(())
}

fn last_body(mail: &MailFake) -> Option<String> {
    mail.sent::<PageNews>()
        .last()
        .and_then(|sent| sent.mailable().body.clone())
}

fn subjects(mail: &MailFake) -> Vec<String> {
    mail.sent::<PageNews>()
        .iter()
        .map(|sent| sent.mailable().subject.clone())
        .collect()
}

#[laravel::test]
async fn an_outage_is_emailed_after_five_minutes_and_its_end_once(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;

    fail(&api).await?;
    minutes(&app, 5).await?;
    assert_eq!(subjects(&mail), Vec::<String>::new());
    minutes(&app, 3).await?;
    assert_eq!(subjects(&mail), ["API is down"]);
    // It is said once, however long it lasts.
    minutes(&app, 30).await?;
    assert_eq!(subjects(&mail).len(), 1);

    pass(&api).await?;
    minutes(&app, 4).await?;
    assert_eq!(subjects(&mail).len(), 1);
    minutes(&app, 3).await?;
    assert_eq!(subjects(&mail), ["API is down", "API works again"]);
    assert_eq!(last_body(&mail).as_deref(), Some("It was down for 38 minutes."));
    minutes(&app, 10).await?;
    assert_eq!(subjects(&mail).len(), 2);
    assert!(PageOutage::query().first_or_fail().await?.resolved_at.is_some());

    // The next outage is one of its own.
    fail(&api).await?;
    minutes(&app, 9).await?;
    assert_eq!(subjects(&mail).len(), 3);

    Ok(())
}

#[laravel::test]
async fn a_long_outage_is_told_in_hours(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;

    fail(&api).await?;
    minutes(&app, 9).await?;
    app.travel(52.minutes());
    pass(&api).await?;
    minutes(&app, 7).await?;

    assert_eq!(
        last_body(&mail).as_deref(),
        Some("It was down for 1 hour and 1 minute.")
    );

    Ok(())
}

#[laravel::test]
async fn an_outage_in_several_parts_is_given_no_length(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;

    fail(&api).await?;
    minutes(&app, 9).await?;
    pass(&api).await?;
    minutes(&app, 2).await?;
    fail(&api).await?;
    minutes(&app, 2).await?;
    pass(&api).await?;
    minutes(&app, 7).await?;

    assert_eq!(subjects(&mail), ["API is down", "API works again"]);
    assert_eq!(last_body(&mail), None);

    Ok(())
}

#[laravel::test]
async fn a_short_outage_emails_nobody(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;

    fail(&api).await?;
    minutes(&app, 4).await?;
    pass(&api).await?;
    minutes(&app, 20).await?;

    // Neither does one that ends while its email is held back for others.
    fail(&api).await?;
    minutes(&app, 6).await?;
    pass(&api).await?;
    minutes(&app, 20).await?;

    mail.assert_nothing_sent();
    app.assert_database_count("page_mails", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_page_that_only_sends_what_the_team_writes_stays_quiet(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let mut page = automatic_page("acme").await?;
    update!(page {
        outage_mails_enabled: false
    })
    .await?;
    let api = shown_monitor(&page, "API").await?;

    fail(&api).await?;
    minutes(&app, 10).await?;
    pass(&api).await?;
    minutes(&app, 10).await?;

    mail.assert_nothing_sent();
    app.assert_database_count("page_outages", 0).await;
    // The flow that would email has nothing to do, so it does not show up in the list of runs either.
    for run in FlowRun::query().get().await? {
        let flow = Flow::find_or_fail(run.flow_id).await?;
        assert!(!flow.name.contains("subscribers"));
    }

    Ok(())
}

#[laravel::test]
async fn what_goes_down_together_shares_an_email(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let mut all = Vec::new();
    for number in 0..10 {
        all.push(shown_monitor(&page, &format!("Shop number {number} in our chain")).await?);
    }

    for monitor in &all {
        fail(monitor).await?;
    }
    minutes(&app, 10).await?;
    assert_eq!(subjects(&mail), ["10 parts are down"]);
    let body = mail.sent::<PageNews>()[0].mailable().body.clone().unwrap();
    assert!(body.contains("- Shop number 0 in our chain\n- Shop number 1 in our chain"));

    // What goes down later is told of in an email of its own.
    let late = shown_monitor(&page, "Checkout").await?;
    fail(&late).await?;
    minutes(&app, 9).await?;
    assert_eq!(subjects(&mail), ["10 parts are down", "Checkout is down"]);

    // One recovery email, once everything works again.
    for monitor in &all {
        pass(monitor).await?;
    }
    minutes(&app, 20).await?;
    assert_eq!(subjects(&mail).len(), 2);
    pass(&late).await?;
    minutes(&app, 10).await?;
    assert_eq!(
        subjects(&mail),
        ["10 parts are down", "Checkout is down", "Everything works again"]
    );

    Ok(())
}

#[laravel::test]
async fn a_hidden_cause_is_nowhere_in_the_email(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let db = monitor("db-7.internal").await?;
    let database = service("Postgres cluster", &db).await?;
    let webshop = service("Shop v2 (Hetzner)", &monitor("web-1.internal").await?).await?;
    needs(&webshop, &database).await?;
    show(&page, &webshop, "Webshop").await?;

    fail(&db).await?;
    minutes(&app, 9).await?;
    assert_eq!(subjects(&mail), ["Webshop is down"]);
    pass(&db).await?;
    minutes(&app, 9).await?;
    assert_eq!(subjects(&mail), ["Webshop is down", "Webshop works again"]);
    assert_eq!(last_body(&mail).as_deref(), Some("It was down for 9 minutes."));

    for sent in mail.sent::<PageNews>() {
        let email = mail::render(sent.mailable().build()?.to("ann@example.com"))?;
        for text in [email.html().unwrap(), email.text().unwrap(), email.subject()] {
            for hidden in ["db-7", "web-1", "Postgres", "Hetzner", "Primary", "refused"] {
                assert!(!text.contains(hidden), "{hidden} is in: {text}");
            }
        }
    }

    Ok(())
}

#[laravel::test]
async fn nothing_is_said_about_a_muted_service(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let db = monitor("Database").await?;
    let database = service("Database", &db).await?;
    let mut muted = service("Webshop", &monitor("Web").await?).await?;
    let other = service("Office", &monitor("Office").await?).await?;
    needs(&muted, &database).await?;
    needs(&other, &database).await?;
    show(&page, &muted, "Webshop").await?;
    show(&page, &other, "Office").await?;
    services::mute(&mut muted).await?;

    fail(&db).await?;
    minutes(&app, 9).await?;

    assert_eq!(subjects(&mail), ["Office is down"]);

    Ok(())
}

#[laravel::test]
async fn a_pause_does_not_count_as_a_recovery(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let mut api = shown_monitor(&page, "API").await?;
    fail(&api).await?;
    minutes(&app, 8).await?;
    assert_eq!(subjects(&mail).len(), 1);

    api.refresh().await?;
    update!(api { paused: true }).await?;
    minutes(&app, 20).await?;
    assert_eq!(subjects(&mail).len(), 1);
    assert!(PageOutage::query().first_or_fail().await?.resolved_at.is_none());

    Ok(())
}

#[laravel::test]
async fn what_leaves_the_page_is_not_mentioned_any_more(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;
    fail(&api).await?;
    minutes(&app, 8).await?;
    assert_eq!(subjects(&mail).len(), 1);

    page.monitors().detach(&api).await?;
    pass(&api).await?;
    minutes(&app, 10).await?;
    assert_eq!(subjects(&mail).len(), 1);
    assert!(PageOutage::query().first_or_fail().await?.resolved_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_standby_server_does_not_settle_outages(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;
    fail(&api).await?;
    minutes(&app, 5).await?;
    app.assert_database_count("page_outage_items", 1).await;

    installation::stand_by().await?;
    app.travel(10.minutes());
    page_outages::settle().await?;

    mail.assert_nothing_sent();
    assert_eq!(PageMailDelivery::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn emailing_subscribers_does_not_count_as_alerting_the_team(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let _mail = mail::fake();
    let page = automatic_page("acme").await?;
    NotificationChannel::factory().create().await?;
    let api = shown_monitor(&page, "API").await?;
    assert_eq!(matching::silent_monitors().await?.len(), 0);

    let mut down_alerts = Flow::query()
        .filter(Flow::name.eq("Down alerts"))
        .first_or_fail()
        .await?;
    flows::enable(&mut down_alerts, false, None).await?;
    assert_eq!(matching::silent_monitors().await?.len(), 1);

    fail(&api).await?;
    let warnings = LogEntry::query()
        .filter(LogEntry::event.eq("alert.nobody_alerted"))
        .count()
        .await?;
    assert_eq!(warnings, 1);

    Ok(())
}

#[laravel::test]
async fn a_test_run_shows_which_pages_would_email_and_sends_nothing(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let api = shown_monitor(&page, "API").await?;
    fail(&api).await?;
    let event = RecordedEvent::query()
        .filter(RecordedEvent::kind.eq("monitor.down"))
        .first_or_fail()
        .await?;
    let flow = Flow::query()
        .filter(Flow::name.eq("Email subscribers about outages"))
        .first_or_fail()
        .await?;
    let version = flows::published(&flow).await?.unwrap();

    let run = runtime::test(&flow, &version, &event, &Default::default()).await?;

    assert_eq!(run.mode, RunMode::Test);
    let step = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id) & FlowRunStep::node_id.eq("subscribers"))
        .first_or_fail()
        .await?;
    assert_eq!(step.status, StepStatus::Succeeded);
    assert_eq!(step.output, Some(json!({ "would_email": ["Acme (1)"] })));
    app.assert_database_count("page_outages", 0).await;
    mail.assert_nothing_sent();
    assert_eq!(
        NodeKind::NotifySubscribers.needs_trigger(),
        Some(&[NodeKind::MonitorDown, NodeKind::ServiceDown][..])
    );

    Ok(())
}

#[laravel::test]
async fn what_a_job_reports_stays_with_the_team(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    let page = automatic_page("acme").await?;
    let backup = create!(Monitor::factory().push() { name: "Backups", status: MonitorStatus::Up, retries: 0 }).await?;
    page.monitors().attach(&backup).await?;

    let address = format!("/api/push/{}", backup.push_token.as_deref().unwrap());
    app.post(format!("{address}/fail?msg=disk-full-on-db-7"))
        .body("dumping customers-table")
        .await
        .assert_ok();
    app.assert_database_has("incidents", json!({ "cause": "disk-full-on-db-7" }))
        .await;
    app.assert_database_has("check_results", json!({ "response": "dumping customers-table" }))
        .await;
    minutes(&app, 9).await?;

    let mut seen = Vec::new();
    for path in ["/status/acme", "/status/acme/feed.xml"] {
        let shown = app.get(path).await.text();
        assert!(shown.contains("Backups"), "{path}");
        seen.push(shown);
    }
    app.post(address).body("wrote customers-table").await.assert_ok();
    minutes(&app, 9).await?;
    assert_eq!(subjects(&mail), ["Backups is down", "Backups works again"]);
    seen.push(app.get("/status/acme/feed.xml").await.text());

    for sent in mail.sent::<PageNews>() {
        let email = mail::render(sent.mailable().build()?.to("ann@example.com"))?;
        seen.extend([
            email.html().unwrap().into(),
            email.text().unwrap().into(),
            email.subject().into(),
        ]);
    }
    for text in seen {
        for hidden in ["disk-full", "db-7", "customers-table"] {
            assert!(!text.contains(hidden), "{hidden} is in: {text}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn an_outage_during_someones_deploy_reads_only_what_it_is_about(_app: Application) -> laravel::Result<()> {
    let page = automatic_page("shop").await?;
    let deployed = shown_monitor(&page, "Deployed").await?;
    let broken = shown_monitor(&page, "Broken").await?;
    let elsewhere = automatic_page("elsewhere").await?;
    let tag = Tag::factory().create().await?;
    deployed.tags().attach(&tag).await?;
    create!(MaintenanceWindow::factory() {
        all_monitors: false,
        selector: Some(Selector {
            tags: Some(vec![Label { id: tag.id, name: tag.name.clone() }]),
            ..Selector::default()
        }),
    })
    .await?;
    update!(Monitor::query() { status: MonitorStatus::Down }).await?;

    let maintenance = maintenance::current_for(&[broken.id]).await?;
    assert_eq!(maintenance.monitor_ids(), Some(Vec::new()));
    let ids = |pages: Vec<StatusPage>| pages.iter().map(|page| page.id).collect::<Vec<_>>();
    assert_eq!(ids(page_outages::covering(&[deployed.id]).await?), [page.id]);
    assert!(page_outages::open(&[deployed.id]).await?.is_empty());
    assert_eq!(ids(page_outages::open(&[broken.id, deployed.id]).await?), [page.id]);

    let items = PageOutageItem::query().get().await?;
    assert_eq!(
        items.iter().map(|item| item.monitor_id).collect::<Vec<_>>(),
        [Some(broken.id)]
    );
    assert!(elsewhere.outage_mails_enabled);

    Ok(())
}
