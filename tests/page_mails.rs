use app::actions::{installation, page_mails};
use app::jobs::SendPageMail;
use app::mail::PageNews;
use app::models::{
    Announcement, ApiKey, Impact, Incident, IncidentMessage, LogEntry, MailConfig, MailSettings, Monitor, PageMail,
    PageMailDelivery, PageMailStatus, PageService, PageSubscriber, Requirement, Service, ServiceRole,
    ServiceRoleMember, StatusPage, User,
};
use laravel::http::client;
use laravel::mail::{Email, Mailable};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::{mail, queue};

async fn page_with_readers(slug: &str, emails: &[&str]) -> laravel::Result<StatusPage> {
    if !MailSettings::query().exists().await? {
        MailSettings::factory().create().await?;
    }
    let page = create!(StatusPage::factory() { name: "Acme", slug, subscriptions_enabled: true }).await?;
    for email in emails {
        create!(PageSubscriber::factory() { status_page_id: page.id, email: *email }).await?;
    }

    Ok(page)
}

fn rendered(news: &PageNews) -> laravel::Result<Email> {
    mail::render(news.build()?.to("ann@example.com"))
}

async fn announce(app: &Application, page: &StatusPage, title: &str) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.post(format!("/status-pages/{}/announcements", page.id))
        .acting_as(&admin)
        .json(json!({ "title": title, "body": "Hold on.", "notify_subscribers": true }))
        .await
        .assert_redirect();

    Ok(())
}

#[laravel::test]
async fn an_announcement_goes_out_only_when_someone_ticks_the_box(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let page = page_with_readers("acme", &["ann@example.com", "bob@example.com"]).await?;
    create!(PageSubscriber::factory().unconfirmed() { status_page_id: page.id, email: "new@example.com" }).await?;
    page_with_readers("other", &["eve@example.com"]).await?;
    let url = format!("/status-pages/{}/announcements", page.id);

    app.post(&url)
        .acting_as(&admin)
        .json(json!({ "title": "Quiet news" }))
        .await
        .assert_redirect();
    mail.assert_nothing_sent();

    app.post(&url)
        .acting_as(&admin)
        .json(json!({ "title": "Loud news", "notify_subscribers": true }))
        .await
        .assert_redirect();
    mail.assert_sent_times::<PageNews>(2);
    mail.assert_sent_to::<PageNews>("ann@example.com");
    mail.assert_sent_to::<PageNews>("bob@example.com");

    let mailing = PageMail::query().first_or_fail().await?;
    assert_eq!((mailing.subject.as_str(), mailing.recipients), ("Loud news", 2));
    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("status_page.subscribers_mailed"))
        .first_or_fail()
        .await?;
    assert_eq!(entry.context["count"], 2);
    assert!(!entry.context.to_string().contains('@'));

    // One that is over is not on the page, so nobody hears about it.
    let announcement = Announcement::query()
        .filter(Announcement::title.eq("Quiet news"))
        .first_or_fail()
        .await?;
    app.put(format!("{url}/{}", announcement.id))
        .acting_as(&admin)
        .json(json!({ "title": "Quiet news", "resolved": true, "notify_subscribers": true }))
        .await
        .assert_redirect();
    mail.assert_sent_times::<PageNews>(2);

    Ok(())
}

#[laravel::test]
async fn an_update_reaches_the_pages_that_show_it_under_their_own_name(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let service = Service::factory().create().await?;
    let role = create!(ServiceRole::factory() {
        service_id: service.id,
        impact: Impact::Critical,
        requirement: Requirement::All,
    })
    .await?;
    let monitor = create!(Monitor::factory() { name: "db-7.internal" }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;
    let shown = page_with_readers("acme", &["ann@example.com"]).await?;
    create!(PageService {
        status_page_id: shown.id,
        service_id: service.id,
        public_name: Some("Checkout"),
        position: 0,
    })
    .await?;
    page_with_readers("other", &["eve@example.com"]).await?;

    app.post(format!("/services/{}/incidents", service.id))
        .acting_as(&admin)
        .json(json!({
            "status": "down",
            "reason": "db-7.internal is on fire",
            "public": false,
            "notify_subscribers": true,
        }))
        .await
        .assert_redirect();
    // Only the team reads it, whatever else was asked.
    mail.assert_nothing_sent();

    let incident = Incident::query().first_or_fail().await?;
    app.post(format!("/incidents/{}/updates", incident.id))
        .acting_as(&admin)
        .json(json!({ "body": "We are on it.", "public": true, "notify_subscribers": true }))
        .await
        .assert_redirect();

    mail.assert_sent_times::<PageNews>(1);
    mail.assert_sent_to::<PageNews>("ann@example.com");
    for sent in mail.sent::<PageNews>() {
        let news = sent.mailable();
        assert_eq!(news.subject, "Update about Checkout");
        assert_eq!(news.body.as_deref(), Some("We are on it."));
        let email = rendered(news)?;
        for body in [email.html().unwrap(), email.text().unwrap()] {
            assert!(!body.contains("db-7"));
            assert!(!body.contains(&service.name));
        }
    }

    Ok(())
}

#[laravel::test]
async fn waiting_mail_says_what_the_page_says_by_then(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let _queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    announce(&app, &page, "db-7.internal is down").await?;
    let mut announcement = Announcement::query().first_or_fail().await?;
    update!(announcement {
        title: "Checkout is down"
    })
    .await?;

    let delivery_id = PageMailDelivery::query().first_or_fail().await?.id;
    app.job(SendPageMail { delivery_id }).await;
    assert_eq!(mail.sent::<PageNews>()[0].mailable().subject, "Checkout is down");

    // An update leaves the page together with its incident.
    let service = Service::factory().create().await?;
    create!(PageService {
        status_page_id: page.id,
        service_id: service.id,
        public_name: None::<String>,
        position: 0,
    })
    .await?;
    let mut incident = create!(Incident {
        service_id: Some(service.id),
        started_at: laravel::now(),
    })
    .await?;
    let update = create!(IncidentMessage {
        incident_id: incident.id,
        author: None::<String>,
        body: "We are on it.",
        is_public: true,
        posted_at: laravel::now(),
    })
    .await?;
    page_mails::tell_update(&incident, &update).await?;
    update!(incident {
        resolved_at: Some(laravel::now().timestamp())
    })
    .await?;
    let waiting = PageMailDelivery::query()
        .filter(PageMailDelivery::status.eq(PageMailStatus::Queued))
        .first_or_fail()
        .await?;
    app.job(SendPageMail {
        delivery_id: waiting.id,
    })
    .await;
    mail.assert_sent_times::<PageNews>(1);

    Ok(())
}

#[laravel::test]
async fn a_delivery_that_runs_twice_emails_once(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    announce(&app, &page, "News").await?;
    mail.assert_sent_times::<PageNews>(1);

    let delivery = PageMailDelivery::query().first_or_fail().await?;
    assert_eq!(delivery.status, PageMailStatus::Sent);
    app.job(SendPageMail {
        delivery_id: delivery.id,
    })
    .await;
    mail.assert_sent_times::<PageNews>(1);

    Ok(())
}

#[laravel::test]
async fn what_was_taken_back_or_unsubscribed_is_not_sent(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers("acme", &["ann@example.com", "bob@example.com"]).await?;
    announce(&app, &page, "Too soon").await?;
    queue.assert_pushed_times::<SendPageMail>(2);

    let ann = PageSubscriber::query()
        .filter(PageSubscriber::email.eq("ann@example.com"))
        .first_or_fail()
        .await?;
    ann.delete().await?;
    let deliveries = PageMailDelivery::query().get().await?;
    let gone = deliveries.iter().find(|row| row.page_subscriber_id.is_none()).unwrap();
    app.job(SendPageMail { delivery_id: gone.id }).await;

    Announcement::query().first_or_fail().await?.delete().await?;
    let left = deliveries.iter().find(|row| row.page_subscriber_id.is_some()).unwrap();
    app.job(SendPageMail { delivery_id: left.id }).await;

    mail.assert_nothing_sent();
    for delivery in PageMailDelivery::query().get().await? {
        assert_eq!(delivery.status, PageMailStatus::Skipped);
    }

    Ok(())
}

fn three_a_minute() -> Application {
    app::testing::configure()
        .with_env("SUBSCRIBER_MAILS_PER_MINUTE", "3")
        .create()
}

#[laravel::test(app = three_a_minute)]
async fn mail_leaves_in_small_batches_on_its_own_queue(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers(
        "acme",
        &["a@example.com", "b@example.com", "c@example.com", "d@example.com"],
    )
    .await?;
    announce(&app, &page, "News").await?;

    queue.assert_pushed_times::<SendPageMail>(3);
    queue.assert_pushed_where::<SendPageMail>(|pushed| pushed.queue() == "subscribers");
    page_mails::dispatch_due().await?;
    queue.assert_pushed_times::<SendPageMail>(3);

    // Without a worker the queue does not pile up...
    app.travel(1.minutes());
    page_mails::dispatch_due().await?;
    queue.assert_pushed_times::<SendPageMail>(3);

    // ...and once those are out, the rest follows.
    update!(PageMailDelivery::query().filter(PageMailDelivery::status.eq(PageMailStatus::Queued)) {
        status: PageMailStatus::Sent,
    })
    .await?;
    page_mails::dispatch_due().await?;
    queue.assert_pushed_times::<SendPageMail>(4);

    Ok(())
}

#[laravel::test]
async fn lost_jobs_are_queued_again_and_old_news_is_dropped(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers("acme", &["ann@example.com", "bob@example.com"]).await?;
    announce(&app, &page, "News").await?;
    queue.assert_pushed_times::<SendPageMail>(2);
    // One job stopped while it was sending: nobody knows whether the email left, so it is not sent again.
    let sending = PageMailDelivery::query().first_or_fail().await?;
    page_mails::mark(sending.id, PageMailStatus::Sending).await?;

    app.travel(61.minutes());
    assert!(page_mails::are_stuck().await?);
    page_mails::dispatch_due().await?;
    queue.assert_pushed_times::<SendPageMail>(3);
    assert_eq!(
        PageMailDelivery::find_or_fail(sending.id).await?.status,
        PageMailStatus::Failed
    );

    app.travel(24.hours());
    page_mails::dispatch_due().await?;
    queue.assert_pushed_times::<SendPageMail>(3);
    assert!(!page_mails::are_stuck().await?);

    Ok(())
}

#[laravel::test]
async fn a_server_that_is_not_active_sends_nothing(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    announce(&app, &page, "News").await?;
    let delivery = PageMailDelivery::query().first_or_fail().await?;
    installation::stand_by().await?;

    app.job(SendPageMail {
        delivery_id: delivery.id,
    })
    .await;
    app.travel(2.hours());
    page_mails::dispatch_due().await?;

    mail.assert_nothing_sent();
    queue.assert_pushed_times::<SendPageMail>(1);
    // It is left as it was, for the server that does the work.
    assert_eq!(
        PageMailDelivery::find_or_fail(delivery.id).await?.status,
        PageMailStatus::Queued
    );

    Ok(())
}

#[laravel::test]
async fn an_email_can_be_unsubscribed_from_in_one_click(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    announce(&app, &page, "News").await?;

    let subscriber = PageSubscriber::query().first_or_fail().await?;
    let url = format!("{}/cancellation", page.subscription_url(&subscriber.token));
    let sent = mail.sent::<PageNews>();
    let email = rendered(sent[0].mailable())?;
    assert_eq!(
        email.headers(),
        [
            ("List-Unsubscribe".to_owned(), format!("<{url}>")),
            (
                "List-Unsubscribe-Post".to_owned(),
                "List-Unsubscribe=One-Click".to_owned()
            ),
        ]
    );
    for body in [email.html().unwrap(), email.text().unwrap()] {
        assert!(body.contains(&url));
    }

    app.assert_database_count("page_subscribers", 1).await;
    app.post(url.strip_prefix(&laravel::config().app.url).unwrap())
        .form([("List-Unsubscribe", "One-Click")])
        .await
        .assert_ok();
    app.assert_database_count("page_subscribers", 0).await;
    // The numbers of what was sent stay.
    let latest = serde_json::to_value(page_mails::latest(&page).await?)?;
    assert_eq!((&latest[0]["recipients"], &latest[0]["sent"]), (&json!(1), &json!(1)));

    Ok(())
}

#[laravel::test]
async fn a_failed_attempt_is_tried_again_and_shows_when_it_was_the_last(app: Application) -> laravel::Result<()> {
    let queue = queue::fake().only::<SendPageMail>();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    MailSettings::query().delete().await?;
    MailSettings::factory()
        .sending_through(MailConfig::Postmark { token: "pm".into() })
        .create()
        .await?;
    announce(&app, &page, "News").await?;
    queue.assert_pushed_times::<SendPageMail>(1);
    let delivery_id = PageMailDelivery::query().first_or_fail().await?.id;
    let http = client::fake().with("*", client::response().status(500));

    app.job(SendPageMail { delivery_id }).await;
    http.assert_sent_count(1);
    assert_eq!(
        PageMailDelivery::find_or_fail(delivery_id).await?.status,
        PageMailStatus::Queued
    );

    page_mails::mark(delivery_id, PageMailStatus::Failed).await?;
    let latest = serde_json::to_value(page_mails::latest(&page).await?)?;
    assert_eq!(latest[0]["failed"], 1);

    Ok(())
}

#[laravel::test]
async fn the_api_can_email_subscribers_too(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = page_with_readers("acme", &["ann@example.com"]).await?;
    let admin = User::factory().create().await?;
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user_id: admin.id,
        name: "Deploys",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    app.post(format!("/api/v1/status-pages/{}/announcements", page.id))
        .token(&token)
        .json(json!({ "title": "Deploy at noon", "notify_subscribers": true }))
        .await
        .assert_created();
    mail.assert_sent_times::<PageNews>(1);

    Ok(())
}
