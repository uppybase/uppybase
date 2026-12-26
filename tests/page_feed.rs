use app::actions::service_incidents;
use app::models::{
    Announcement, AnnouncementLevel, Impact, Incident, Monitor, MonitorStatus, PageService, Requirement, Service,
    ServiceRole, ServiceRoleMember, StatusPage,
};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_feed_lists_outages_recoveries_and_announcements_newest_first(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let page = create!(StatusPage::factory() { name: "Acme", slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    page.monitors().attach(&api).await?;
    let started_at = laravel::now().minus(2.hours()).timestamp();
    create!(Incident {
        monitor_id: api.id,
        started_at,
        resolved_at: laravel::now().minus(1.hour()).timestamp(),
        cause: "connection refused by 10.0.0.9".to_owned(),
    })
    .await?;
    create!(Announcement {
        status_page_id: page.id,
        title: "Slow payments",
        body: Some("Our supplier is on it.".to_owned()),
        level: AnnouncementLevel::Info,
    })
    .await?;

    let response = app.get("/status/acme/feed.xml").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/rss+xml; charset=utf-8")
        .assert_header_missing("set-cookie");
    let feed = response.text();

    let places = ["Slow payments", "API works again", "API is down"]
        .map(|title| feed.find(&format!("<title>{title}</title>")).expect(title));
    assert!(places.is_sorted());
    assert!(feed.contains("Our supplier is on it."));
    assert!(!feed.contains("10.0.0.9"));

    // A reader tells items apart by their guid, so it stays the same until the item is another one.
    app.travel(1.minute());
    let guids = |feed: &str| -> Vec<String> {
        feed.lines()
            .filter(|line| line.starts_with("<guid"))
            .map(str::to_owned)
            .collect()
    };
    let later = app.get("/status/acme/feed.xml").await.text();
    assert_eq!(guids(&feed), guids(&later));
    assert_eq!(guids(&feed).len(), 3);

    Ok(())
}

#[laravel::test]
async fn what_people_write_cannot_break_the_feed(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { name: "Fish & <Chips>", slug: "acme" }).await?;
    create!(Announcement {
        status_page_id: page.id,
        title: "</title><b>\"A\" & 'B'\u{8}",
        body: Some("1 < 2\n<script>alert(1)</script>".to_owned()),
        level: AnnouncementLevel::Info,
    })
    .await?;

    let feed = app.get("/status/acme/feed.xml").await.text();

    assert!(feed.contains("<title>Fish &amp; &lt;Chips&gt;</title>"));
    assert!(feed.contains("<title>&lt;/title&gt;&lt;b&gt;&quot;A&quot; &amp; &#39;B&#39;</title>"));
    // Readers show a description as HTML, so what was typed stays text in there too.
    assert!(feed.contains("1 &amp;lt; 2&lt;br&gt;&amp;lt;script&amp;gt;"));
    assert!(!feed.contains('\u{8}'));

    Ok(())
}

#[laravel::test]
async fn the_feed_keeps_the_cause_of_an_outage_hidden(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let node = create!(Monitor::factory() { name: "secret-pg", status: MonitorStatus::Down }).await?;
    let service = create!(Service::factory() { name: "secret-shop" }).await?;
    let role = create!(ServiceRole::factory() {
        service_id: service.id,
        name: "secret-cluster",
        impact: Impact::Critical,
        requirement: Requirement::Redundant,
    })
    .await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: node.id
    })
    .await?;
    create!(PageService {
        status_page_id: page.id,
        service_id: service.id,
        public_name: Some("Webshop".to_owned()),
        position: 0,
    })
    .await?;
    service_incidents::sync().await?;

    let response = app.get("/status/acme/feed.xml").await;

    response.assert_see("Webshop is down").assert_dont_see("secret");

    Ok(())
}

#[laravel::test]
async fn an_unpublished_page_has_no_feed(app: Application) -> laravel::Result<()> {
    create!(StatusPage::factory().unpublished() { slug: "draft" }).await?;

    app.get("/status/draft/feed.xml").await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn readers_can_find_the_feed_from_the_page(app: Application) -> laravel::Result<()> {
    create!(StatusPage::factory() { slug: "acme" }).await?;

    app.get("/status/acme")
        .await
        .assert_ok()
        .assert_see("application/rss+xml")
        .assert_see("/status/acme/feed.xml");

    Ok(())
}
