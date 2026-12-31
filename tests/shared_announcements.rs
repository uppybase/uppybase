use app::mail::PageNews;
use app::models::{
    Announcement, AnnouncementLevel, ApiAccess, ApiKey, LogEntry, MailSettings, Monitor, MonitorGroup, MonitorStatus,
    PageMail, PageMailDelivery, PageMailStatus, PageService, PageSubscriber, Service, ServiceRole, ServiceRoleMember,
    SharedAnnouncement, StatusPage, User,
};
use laravel::mail::Mailable;
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::{db, mail};
use serde_json::Value;

async fn page(name: &str) -> laravel::Result<StatusPage> {
    create!(StatusPage::factory() { name, slug: name.to_lowercase(), subscriptions_enabled: true }).await
}

async fn show(page: &StatusPage, monitor: &Monitor) -> laravel::Result<()> {
    db::table("monitor_status_page")
        .insert(db::values! { status_page_id: page.id, monitor_id: monitor.id, position: 0 })
        .await?;

    Ok(())
}

async fn follow(page: &StatusPage, emails: &[&str]) -> laravel::Result<()> {
    for email in emails {
        create!(PageSubscriber::factory() { status_page_id: page.id, email: *email }).await?;
    }

    Ok(())
}

async fn preview(app: &Application, admin: &User, pages: Value) -> Value {
    app.post("/announcements/preview")
        .acting_as(admin)
        .json(json!({ "pages": pages }))
        .await
        .assert_ok()
        .json()
}

/// Posts on these published pages, chosen by hand.
async fn post(app: &Application, admin: &User, pages: &[&StatusPage]) -> laravel::Result<SharedAnnouncement> {
    let ids: Vec<Uuid> = pages.iter().map(|page| page.id).collect();

    app.post("/announcements")
        .acting_as(admin)
        .json(json!({
            "title": "Host is down",
            "body": "We are on it.",
            "level": "critical",
            "pages": { "page_ids": ids },
            "shown": { "pages": ids, "unpublished": [] },
        }))
        .await
        .assert_redirect();

    SharedAnnouncement::query()
        .order_by(SharedAnnouncement::id.desc())
        .first_or_fail()
        .await
}

async fn on(page: &StatusPage) -> laravel::Result<Announcement> {
    Announcement::query()
        .filter(Announcement::status_page_id.eq(page.id))
        .first_or_fail()
        .await
}

async fn context_of(event: &str) -> laravel::Result<Value> {
    let entry = LogEntry::query()
        .filter(LogEntry::event.eq(event))
        .first_or_fail()
        .await?;

    Ok(json!(entry.context))
}

#[laravel::test]
async fn only_admins_get_to_shared_announcements(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let acme = page("Acme").await?;
    let shared = post(&app, &admin, &[&acme]).await?;
    let url = format!("/announcements/{}", shared.id);
    let text = json!({ "title": "Mine", "level": "info", "pages": { "all_published": true }, "shown": { "pages": [acme.id], "unpublished": [] } });

    for url in ["/announcements", "/announcements/create", &url] {
        app.get(url).acting_as(&viewer).await.assert_forbidden();
        app.get(url).acting_as(&admin).await.assert_ok();
    }
    for url in ["/announcements", "/announcements/preview", &format!("{url}/resolution")] {
        app.post(url).acting_as(&viewer).json(&text).await.assert_forbidden();
    }
    app.put(&url).acting_as(&viewer).json(&text).await.assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();
    app.delete(format!("{url}/resolution"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    assert_eq!(Announcement::query().count().await?, 1);
    assert_eq!(on(&acme).await?.title, "Host is down");

    Ok(())
}

#[laravel::test]
async fn a_preview_names_the_pages_and_counts_emails_and_people(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let admin = User::factory().create().await?;
    let (acme, bolt) = (page("Acme").await?, page("Bolt").await?);
    let quiet = create!(StatusPage::factory() { name: "Quiet" }).await?;
    let mut draft = page("Draft").await?;
    update!(draft { published: false }).await?;
    follow(&acme, &["ann@example.com", "bob@example.com"]).await?;
    follow(&bolt, &["ann@example.com"]).await?;
    follow(&quiet, &["eve@example.com"]).await?;
    follow(&draft, &["dan@example.com"]).await?;
    create!(PageSubscriber::factory().unconfirmed() { status_page_id: bolt.id, email: "new@example.com" }).await?;

    let ids = [acme.id, bolt.id, quiet.id, draft.id];
    let found = preview(&app, &admin, json!({ "page_ids": ids })).await;
    assert_eq!(
        found,
        json!({
            "pages": [
                { "id": acme.id, "name": "Acme" },
                { "id": bolt.id, "name": "Bolt" },
                { "id": quiet.id, "name": "Quiet" },
            ],
            "unpublished": [{ "id": draft.id, "name": "Draft" }],
            "emails": 3,
            "people": 2,
        })
    );

    let published: Value = preview(&app, &admin, json!({ "all_published": true })).await;
    assert_eq!(published["pages"].as_array().map(Vec::len), Some(3));
    assert_eq!(published["unpublished"], json!([]));
    assert_eq!(Announcement::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn labels_find_the_pages_that_show_a_monitor_directly_or_in_a_service(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let host = create!(MonitorGroup { name: "Host 7" }).await?;
    let web = create!(Monitor::factory() { group_id: host.id }).await?;
    let database = create!(Monitor::factory() { group_id: host.id }).await?;
    let elsewhere = Monitor::factory().create().await?;
    let service = Service::factory().create().await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: database.id
    })
    .await?;

    let (direct, through) = (page("Direct").await?, page("Through").await?);
    let other = page("Other").await?;
    show(&direct, &web).await?;
    show(&other, &elsewhere).await?;
    create!(PageService {
        status_page_id: through.id,
        service_id: service.id,
        position: 0
    })
    .await?;

    let found: Value = preview(&app, &admin, json!({ "selector": { "groups": ["Host 7"] } })).await;
    assert_eq!(
        found["pages"],
        json!([{ "id": direct.id, "name": "Direct" }, { "id": through.id, "name": "Through" }])
    );
    // Labels nobody chose yet are not everything.
    let none: Value = preview(&app, &admin, json!({ "selector": { "groups": null } })).await;
    assert_eq!(none["pages"], json!([]));

    app.get(format!("/announcements/create?monitors={},{}", web.id, elsewhere.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("chosen", 2);
    app.get(format!("/announcements/create?group={}", host.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("chosen", 0)
        .equals("selector.groups.0.name", "Host 7");

    Ok(())
}

#[laravel::test]
async fn an_outage_starts_with_the_pages_that_show_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let down = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let up = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    let (hit, fine) = (page("Hit").await?, page("Fine").await?);
    show(&hit, &down).await?;
    show(&fine, &up).await?;

    app.get("/announcements/create?outage=true")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("chosen", json!([hit.id]));

    Ok(())
}

#[laravel::test]
async fn it_is_posted_on_every_page_and_emailed_to_each_of_them(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let (acme, bolt) = (page("Acme").await?, page("Bolt").await?);
    let mut draft = page("Draft").await?;
    update!(draft { published: false }).await?;
    follow(&acme, &["ann@example.com", "bob@example.com"]).await?;
    follow(&bolt, &["ann@example.com"]).await?;
    follow(&draft, &["dan@example.com"]).await?;
    // The cached page must not keep showing what was there before...
    app.get("/status/bolt")
        .await
        .assert_inertia()
        .has_count("status.announcements", 0);

    app.post("/announcements")
        .acting_as(&admin)
        .json(json!({
            "title": "Host is down",
            "level": "critical",
            "notify_subscribers": true,
            "pages": { "page_ids": [acme.id, bolt.id, draft.id] },
            "shown": { "pages": [acme.id, bolt.id], "unpublished": [draft.id] },
        }))
        .await
        .assert_redirect();

    app.get("/status/bolt")
        .await
        .assert_inertia()
        .equals("status.announcements.0.title", "Host is down")
        .equals("status.announcements.0.level", "critical");
    assert_eq!(on(&draft).await?.title, "Host is down");
    mail.assert_sent_times::<PageNews>(3);
    assert_eq!(PageMail::query().count().await?, 2);
    assert_eq!(
        PageMail::query()
            .filter(PageMail::status_page_id.eq(acme.id))
            .first_or_fail()
            .await?
            .recipients,
        2
    );

    let context = context_of("shared_announcement.created").await?;
    assert_eq!((&context["count"], &context["emails"]), (&json!(3), &json!(3)));
    assert!(!context.to_string().contains('@'));

    Ok(())
}

#[laravel::test]
async fn nothing_is_posted_when_the_pages_are_not_the_ones_that_were_shown(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut acme = page("Acme").await?;
    let bolt = page("Bolt").await?;
    let group = create!(MonitorGroup { name: "Host 7" }).await?;
    let monitor = create!(Monitor::factory() { group_id: group.id }).await?;
    show(&acme, &monitor).await?;
    let send = async |pages: Value, shown: &[&StatusPage]| {
        let shown: Vec<Uuid> = shown.iter().map(|page| page.id).collect();

        app.post("/announcements")
            .acting_as(&admin)
            .json(json!({ "title": "Host is down", "level": "info", "pages": pages, "shown": { "pages": shown, "unpublished": [] } }))
            .await
    };
    let by_label = json!({ "selector": { "groups": ["Host 7"] } });

    // Published since, as many but other ones by label, and taken offline since.
    send(json!({ "all_published": true }), &[&acme])
        .await
        .assert_invalid(&["pages"]);
    send(by_label.clone(), &[&bolt]).await.assert_invalid(&["pages"]);
    update!(acme { published: false }).await?;
    send(by_label.clone(), &[&acme]).await.assert_invalid(&["pages"]);
    send(json!({ "page_ids": [] }), &[]).await.assert_invalid(&["pages"]);
    assert_eq!(Announcement::query().count().await?, 0);
    assert_eq!(SharedAnnouncement::query().count().await?, 0);

    update!(acme { published: true }).await?;
    send(by_label, &[&acme]).await.assert_redirect();
    assert_eq!(Announcement::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_change_for_all_pages_leaves_a_page_with_its_own_text_alone(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let (acme, bolt, core) = (page("Acme").await?, page("Bolt").await?, page("Core").await?);
    follow(&acme, &["ann@example.com"]).await?;
    follow(&bolt, &["bob@example.com"]).await?;
    follow(&core, &["cas@example.com"]).await?;
    let shared = post(&app, &admin, &[&acme, &bolt, &core]).await?;
    let url = format!("/announcements/{}", shared.id);

    let own = on(&bolt).await?;
    app.put(format!("/status-pages/{}/announcements/{}", bolt.id, own.id))
        .acting_as(&admin)
        .json(json!({ "title": "Only your shop is down", "level": "critical" }))
        .await
        .assert_redirect();
    let resolved = on(&core).await?;
    app.put(format!("/status-pages/{}/announcements/{}", core.id, resolved.id))
        .acting_as(&admin)
        .json(json!({ "title": resolved.title, "body": resolved.body, "resolved": true }))
        .await
        .assert_redirect();

    app.get(&url)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("copies.0.own", json!(null))
        .equals("copies.1.own.title", "Only your shop is down")
        .equals("copies.2.own", json!(null))
        .equals("copies.0.readers", 1);
    app.get("/announcements")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals(
            "announcements.data.0.tally",
            json!({ "pages": 3, "open": 2, "own_text": 1 }),
        );

    let change = json!({ "title": "Back in an hour", "body": "", "level": "warning", "notify_subscribers": true });
    app.put(&url).acting_as(&admin).json(&change).await.assert_redirect();
    assert_eq!(on(&acme).await?.title, "Back in an hour");
    assert_eq!(on(&acme).await?.level, AnnouncementLevel::Warning);
    assert_eq!(on(&bolt).await?.title, "Only your shop is down");
    // Resolved there, so it follows the text but stays off the page and is not emailed.
    assert_eq!(on(&core).await?.title, "Back in an hour");
    assert!(on(&core).await?.resolved_at.is_some());
    mail.assert_sent_times::<PageNews>(1);
    mail.assert_sent_to::<PageNews>("ann@example.com");
    let context = context_of("shared_announcement.updated").await?;
    assert_eq!((&context["count"], &context["left_alone"]), (&json!(2), &json!(1)));

    // Only what someone saw and chose is replaced.
    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "title": "Fixed soon", "level": "info", "overwrite": [{ "id": own.id, "updated_at": on(&bolt).await?.updated_at }] }))
        .await
        .assert_redirect();
    assert_eq!(on(&bolt).await?.title, "Fixed soon");
    app.get("/status/bolt")
        .await
        .assert_inertia()
        .equals("status.announcements.0.title", "Fixed soon");

    Ok(())
}

#[laravel::test]
async fn a_text_that_changed_after_someone_saw_it_is_not_replaced(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let (acme, bolt) = (page("Acme").await?, page("Bolt").await?);
    follow(&bolt, &["bob@example.com"]).await?;
    let shared = post(&app, &admin, &[&acme, &bolt]).await?;
    let url = format!("/announcements/{}", shared.id);
    let own_url = format!("/status-pages/{}/announcements/{}", bolt.id, on(&bolt).await?.id);
    let say = async |title: &str| {
        app.put(&own_url)
            .acting_as(&admin)
            .json(json!({ "title": title }))
            .await
            .assert_redirect();
    };

    say("Only your shop is down").await;
    let page = app.get(&url).acting_as(&admin).await.assert_inertia();
    let seen = json!([{ "id": page.prop("copies.1.id"), "updated_at": page.prop("copies.1.updated_at") }]);
    say("Your shop works, your mail does not").await;

    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "title": "Fixed soon", "level": "info", "notify_subscribers": true, "overwrite": seen }))
        .await
        .assert_invalid(&["overwrite"]);
    assert_eq!(on(&bolt).await?.title, "Your shop works, your mail does not");
    assert_eq!(on(&acme).await?.title, "Host is down", "nothing changes at all");
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_form_without_pages_says_what_was_looked_for(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let monitors = format!("monitors={}", monitor.id);

    for (query, missed) in [
        (monitors.as_str(), json!("monitors")),
        ("outage=true", json!("outage")),
        ("", json!(null)),
    ] {
        app.get(format!("/announcements/create?{query}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .equals("missed", missed);
    }

    Ok(())
}

#[laravel::test]
async fn it_is_resolved_and_reopened_on_all_pages_together(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (acme, bolt, core) = (page("Acme").await?, page("Bolt").await?, page("Core").await?);
    let elsewhere = page("Elsewhere").await?;
    create!(Announcement::factory() { status_page_id: elsewhere.id }).await?;
    let shared = post(&app, &admin, &[&acme, &bolt, &core]).await?;
    let url = format!("/announcements/{}/resolution", shared.id);

    let mut own = on(&bolt).await?;
    update!(own {
        title: "Only your shop is down"
    })
    .await?;
    let mut earlier = on(&core).await?;
    let moment = laravel::now().minus(1.hour()).timestamp();
    update!(earlier {
        resolved_at: Some(moment)
    })
    .await?;
    let earlier = on(&core).await?;

    app.post(&url).acting_as(&admin).await.assert_redirect();
    assert!(on(&acme).await?.resolved_at.is_some());
    assert!(
        on(&bolt).await?.resolved_at.is_some(),
        "own text does not keep it on the page"
    );
    assert_eq!(on(&core).await?.resolved_at, earlier.resolved_at);
    assert!(on(&elsewhere).await?.resolved_at.is_none());
    app.get("/status/bolt")
        .await
        .assert_inertia()
        .has_count("status.announcements", 0);
    assert_eq!(context_of("shared_announcement.resolved").await?["count"], 2);

    app.delete(&url).acting_as(&admin).await.assert_redirect();
    assert!(on(&acme).await?.resolved_at.is_none());
    assert_eq!(on(&bolt).await?.title, "Only your shop is down");
    assert!(on(&bolt).await?.resolved_at.is_none());
    assert_eq!(on(&core).await?.resolved_at, earlier.resolved_at, "resolved by itself");
    app.get("/status/bolt")
        .await
        .assert_inertia()
        .has_count("status.announcements", 1);

    // Nothing is resolved together any more, so reopening again changes nothing.
    app.delete(&url).acting_as(&admin).await.assert_redirect();
    assert_eq!(on(&core).await?.resolved_at, earlier.resolved_at);

    Ok(())
}

#[laravel::test]
async fn it_is_deleted_everywhere_but_one_page_deletes_only_its_own(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (acme, bolt, core) = (page("Acme").await?, page("Bolt").await?, page("Core").await?);
    let shared = post(&app, &admin, &[&acme, &bolt, &core]).await?;
    let url = format!("/announcements/{}", shared.id);

    app.delete(format!(
        "/status-pages/{}/announcements/{}",
        core.id,
        on(&core).await?.id
    ))
    .acting_as(&admin)
    .await
    .assert_redirect();
    app.get(&url)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("copies", 2)
        .equals("announcement.pages", 3);

    app.delete(&url)
        .acting_as(&admin)
        .await
        .assert_redirect_to("/announcements");
    assert_eq!(Announcement::query().count().await?, 0);
    assert_eq!(SharedAnnouncement::query().count().await?, 0);
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.announcements", 0);

    Ok(())
}

#[laravel::test]
async fn nothing_outside_tells_that_other_pages_got_the_same(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let (acme, bolt) = (page("Acme").await?, page("Bolt").await?);
    follow(&acme, &["ann@example.com"]).await?;
    follow(&bolt, &["bob@example.com"]).await?;
    let ids = [acme.id, bolt.id];
    app.post("/announcements")
        .acting_as(&admin)
        .json(json!({
            "title": "Host is down",
            "level": "critical",
            "notify_subscribers": true,
            "pages": { "page_ids": ids },
            "shown": { "pages": ids, "unpublished": [] },
        }))
        .await
        .assert_redirect();
    let shared = SharedAnnouncement::query().first_or_fail().await?.id.to_string();
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: &admin,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access: ApiAccess::Read,
    })
    .await?;

    for url in ["/status/acme", "/status/acme/feed.xml", "/status/acme/badge.svg"] {
        let body = app.get(url).await.assert_ok().text();

        for hidden in [shared.as_str(), "shared_announcement", "Bolt", "bolt"] {
            assert!(!body.contains(hidden), "{url} tells of {hidden}");
        }
    }
    let status = app.get("/status/acme").await.assert_inertia();
    let mut keys: Vec<&str> = status
        .prop("status.announcements.0")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|announcement| announcement.keys().map(String::as_str))
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["body", "level", "posted_at", "title"]);

    // The very same moment on two pages would tell as much as an id.
    assert_ne!(on(&acme).await?.created_at, on(&bolt).await?.created_at);

    for sent in mail.sent::<PageNews>() {
        let email = format!("{:?}", mail::render(sent.mailable().build()?.to("ann@example.com"))?);

        assert!(!email.contains(&shared));
        assert_ne!(email.contains("Acme"), email.contains("Bolt"));
    }

    app.get(format!("/api/v1/status-pages/{}/announcements", acme.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_dont_see(&shared)
        .assert_dont_see("shared");

    Ok(())
}

#[laravel::test]
async fn two_hundred_pages_with_thousands_of_readers_are_told_in_the_background(
    app: Application,
) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    let _queue = laravel::queue::fake();
    let admin = User::factory().create().await?;
    db::query!(
        "INSERT INTO status_pages (id, name, slug, published, subscriptions_enabled, theme, created_at, updated_at)
         SELECT gen_random_uuid(), 'Client ' || n, 'client-' || n, true, true, 'auto', now(), now()
         FROM generate_series(1, 200) AS n"
    )
    .insert()
    .await?;
    db::query!(
        "INSERT INTO page_subscribers (id, status_page_id, email, token, confirmed_at, created_at, updated_at)
         SELECT gen_random_uuid(), status_pages.id, n || '@example.com', md5(slug || n) || md5(n::text), now(), now(), now()
         FROM status_pages CROSS JOIN generate_series(1, 20) AS n"
    )
    .insert()
    .await?;
    let ids: Vec<Uuid> = StatusPage::query().pluck(StatusPage::id).await?;

    app.post("/announcements")
        .acting_as(&admin)
        .json(json!({
            "title": "Host is down",
            "level": "critical",
            "notify_subscribers": true,
            "pages": { "all_published": true },
            "shown": { "pages": ids, "unpublished": [] },
        }))
        .await
        .assert_redirect();

    assert_eq!(Announcement::query().count().await?, 200);
    assert_eq!(PageMailDelivery::query().count().await?, 4_000);
    // Only a minute's worth is on the queue; the scheduler does the rest.
    let queued = PageMailDelivery::query()
        .filter(PageMailDelivery::status.eq(PageMailStatus::Queued))
        .count()
        .await?;
    assert!(queued > 0 && queued < 200, "{queued} queued");

    Ok(())
}
