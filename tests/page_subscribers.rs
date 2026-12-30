use app::actions::{installation, page_subscribers, retention};
use app::jobs::SendSubscriptionConfirmation;
use app::mail::{ConfirmSubscription, Sender};
use app::models::{LogEntry, MailSettings, PageSubscriber, StatusPage, User};
use laravel::mail::{self, Mailable};
use laravel::model::create;
use laravel::str::uuid7;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

const DOMAIN: &str = "status.acme.test";

async fn page() -> laravel::Result<StatusPage> {
    MailSettings::factory().create().await?;

    create!(StatusPage::factory() { name: "Acme", slug: "acme", subscriptions_enabled: true }).await
}

async fn sign_up(app: &Application, email: &str) -> TestResponse {
    app.post("/status/acme/subscribers")
        .json(json!({ "email": email }))
        .await
}

#[laravel::test]
async fn an_address_counts_once_its_reader_confirmed_it(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = page().await?;

    sign_up(&app, "Ann@Example.com").await.assert_status(202);

    let subscriber = PageSubscriber::query().first_or_fail().await?;
    assert_eq!(subscriber.email, "ann@example.com");
    assert_eq!(page_subscribers::count(&page).await?, 0);
    let url = page.subscription_url(&subscriber.token);
    mail.assert_sent_to::<ConfirmSubscription>("ann@example.com");
    mail.assert_sent_where::<ConfirmSubscription>(|sent| sent.mailable().url == url);

    // Opening the link, as a mail scanner does, only shows the button.
    let path = format!("/status/acme/subscription/{}", subscriber.token);
    app.get(&path)
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer")
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("status/Subscription")
        .equals("state", "unconfirmed");
    assert_eq!(page_subscribers::count(&page).await?, 0);

    app.post(format!("{path}/confirmation")).await.assert_ok();
    assert_eq!(page_subscribers::count(&page).await?, 1);
    app.get(&path).await.assert_inertia().equals("state", "confirmed");

    Ok(())
}

#[laravel::test]
async fn the_answer_never_says_whether_an_address_is_known(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let page = page().await?;
    create!(PageSubscriber::factory() { status_page_id: page.id, email: "known@example.com" }).await?;
    create!(PageSubscriber::factory().unconfirmed() {
        status_page_id: page.id,
        email: "waiting@example.com",
        confirmation_sent_at: Some(laravel::now().timestamp()),
    })
    .await?;

    let new = sign_up(&app, "new@example.com").await;
    let known = sign_up(&app, "known@example.com").await;
    let waiting = sign_up(&app, "waiting@example.com").await;
    let script = app
        .post("/status/acme/subscribers")
        .json(json!({ "email": "bot@example.com", "website": "https://spam.test" }))
        .await;

    for response in [&known, &waiting, &script] {
        response.assert_status(202);
        assert_eq!(response.text(), new.text());
    }
    mail.assert_sent_times::<ConfirmSubscription>(1);
    mail.assert_sent_to::<ConfirmSubscription>("new@example.com");
    app.assert_database_missing("page_subscribers", json!({ "email": "bot@example.com" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn an_address_gets_one_confirmation_an_hour(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let mail = mail::fake();
    page().await?;

    sign_up(&app, "ann@example.com").await.assert_status(202);
    sign_up(&app, "ann@example.com").await.assert_status(202);
    mail.assert_sent_times::<ConfirmSubscription>(1);

    // The same job, delivered by the queue a second time.
    let subscriber = PageSubscriber::query().first_or_fail().await?;
    app.job(SendSubscriptionConfirmation {
        subscriber_id: subscriber.id,
        reference: uuid7(),
    })
    .await;
    mail.assert_sent_times::<ConfirmSubscription>(1);

    app.travel(61.minutes());
    sign_up(&app, "ann@example.com").await.assert_status(202);
    mail.assert_sent_times::<ConfirmSubscription>(2);

    Ok(())
}

#[laravel::test]
async fn sign_ups_from_one_place_are_slowed_down(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    page().await?;

    for number in 0..5 {
        sign_up(&app, &format!("ann{number}@example.com"))
            .await
            .assert_status(202);
    }
    sign_up(&app, "ann6@example.com").await.assert_status(429);

    Ok(())
}

#[laravel::test]
async fn an_address_that_is_none_is_refused(app: Application) -> laravel::Result<()> {
    page().await?;

    sign_up(&app, "nobody").await.assert_status(422);
    app.assert_database_count("page_subscribers", 0).await;

    Ok(())
}

#[laravel::test]
async fn unsubscribing_takes_a_post_and_works_from_a_mail_program(app: Application) -> laravel::Result<()> {
    let page = page().await?;
    let subscriber = create!(PageSubscriber::factory() { status_page_id: page.id }).await?;
    let path = format!("/status/acme/subscription/{}/cancellation", subscriber.token);

    app.get(&path).await.assert_inertia().equals("state", "confirmed");
    app.assert_database_count("page_subscribers", 1).await;

    // What a mail program sends for one-click unsubscribing, and may send again.
    for _ in 0..2 {
        app.post(&path)
            .form([("List-Unsubscribe", "One-Click")])
            .await
            .assert_ok()
            .assert_header_missing("set-cookie");
    }
    app.assert_database_count("page_subscribers", 0).await;
    app.get(&path).await.assert_inertia().equals("state", "unknown");

    Ok(())
}

#[laravel::test]
async fn a_token_opens_only_its_own_page(app: Application) -> laravel::Result<()> {
    let page = page().await?;
    let subscriber = create!(PageSubscriber::factory().unconfirmed() { status_page_id: page.id }).await?;
    create!(StatusPage::factory() { slug: "other", subscriptions_enabled: true }).await?;
    let path = format!("/status/other/subscription/{}", subscriber.token);

    app.get(&path)
        .await
        .assert_inertia()
        .equals("state", "unknown")
        .equals("email", json!(null));
    app.post(format!("{path}/confirmation")).await.assert_not_found();
    app.post(format!("{path}/cancellation")).await.assert_ok();
    app.assert_database_count("page_subscribers", 1).await;

    Ok(())
}

#[laravel::test]
async fn subscribing_works_on_a_custom_domain(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    MailSettings::factory().create().await?;
    create!(StatusPage::factory() { slug: "acme", custom_domain: DOMAIN, subscriptions_enabled: true }).await?;

    app.post("/subscribers")
        .header("host", DOMAIN)
        .json(json!({ "email": "ann@example.com" }))
        .await
        .assert_status(202)
        .assert_header_missing("set-cookie");
    let token = PageSubscriber::query().first_or_fail().await?.token;
    mail.assert_sent_where::<ConfirmSubscription>(|sent| {
        sent.mailable().url == format!("https://{DOMAIN}/subscription/{token}")
    });

    app.get(format!("/subscription/{token}"))
        .header("host", DOMAIN)
        .await
        .assert_inertia()
        .component("status/Subscription")
        .url(&format!("/subscription/{token}"));
    app.post(format!("/subscription/{token}/confirmation"))
        .header("host", DOMAIN)
        .await
        .assert_ok();
    app.post(format!("/subscription/{token}/cancellation"))
        .header("host", DOMAIN)
        .await
        .assert_ok();
    app.assert_database_count("page_subscribers", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_confirmation_names_the_page_and_not_the_installation(_app: Application) -> laravel::Result<()> {
    let message = ConfirmSubscription {
        sender: Sender {
            from: Some("news@acme.test".into()),
            reply_to: None,
        },
        reference: uuid7(),
        page: "Acme <status>".into(),
        page_url: "https://status.acme.test".into(),
        url: "https://status.acme.test/subscription/abc".into(),
    }
    .build()?;
    let email = mail::render(message.to("ann@example.com"))?;
    let html = email.html().unwrap();

    assert!(html.contains("Acme &lt;status&gt;"));
    assert!(html.contains("https://status.acme.test/subscription/abc"));
    for body in [html, email.text().unwrap()] {
        assert!(!body.contains(&laravel::config().app.url));
        assert!(!body.contains("uppybase"));
    }

    Ok(())
}

#[laravel::test]
async fn a_page_that_takes_no_subscribers_says_nothing(app: Application) -> laravel::Result<()> {
    MailSettings::factory().create().await?;
    create!(StatusPage::factory() { slug: "acme" }).await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("page.can_subscribe", false);
    sign_up(&app, "ann@example.com").await.assert_not_found();
    app.assert_database_count("page_subscribers", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_server_that_does_not_do_the_work_changes_no_subscription(app: Application) -> laravel::Result<()> {
    let page = page().await?;
    let subscriber = create!(PageSubscriber::factory().unconfirmed() { status_page_id: page.id }).await?;
    let path = format!("/status/acme/subscription/{}", subscriber.token);
    installation::stand_by().await?;

    sign_up(&app, "ann@example.com").await.assert_status(503);
    app.post(format!("{path}/confirmation")).await.assert_status(503);
    app.post(format!("{path}/cancellation")).await.assert_status(503);
    app.assert_database_count("page_subscribers", 1).await;

    let mail = mail::fake();
    app.job(SendSubscriptionConfirmation {
        subscriber_id: subscriber.id,
        reference: uuid7(),
    })
    .await;
    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn subscribing_needs_working_mail(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let form = json!({ "name": "Acme", "slug": "acme", "subscriptions_enabled": true });

    app.post("/status-pages")
        .acting_as(&admin)
        .json(form.clone())
        .await
        .assert_invalid(&["subscriptions_enabled"]);

    MailSettings::factory().create().await?;
    app.post("/status-pages")
        .acting_as(&admin)
        .json(form)
        .await
        .assert_redirect_to("/status-pages");

    let page = StatusPage::query().first_or_fail().await?;
    assert!(page.subscriptions_enabled);
    assert!(!page.outage_mails_enabled);

    // A client that does not know the setting leaves it as it was.
    app.put(format!("/status-pages/{}", page.id))
        .acting_as(&admin)
        .json(json!({ "name": "Acme", "slug": "acme" }))
        .await
        .assert_redirect_to("/status-pages");
    assert!(StatusPage::find_or_fail(page.id).await?.subscriptions_enabled);
    app.put(format!("/status-pages/{}", page.id))
        .acting_as(&admin)
        .json(json!({ "name": "Acme", "slug": "acme", "subscriptions_enabled": false }))
        .await
        .assert_redirect_to("/status-pages");

    for event in [
        "status_page.subscriptions_enabled",
        "status_page.subscriptions_disabled",
    ] {
        assert_eq!(LogEntry::query().filter(LogEntry::event.eq(event)).count().await?, 1);
    }

    Ok(())
}

#[laravel::test]
async fn only_admins_see_and_remove_addresses(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let page = page().await?;
    let ann = create!(PageSubscriber::factory() { status_page_id: page.id, email: "ann@example.com" }).await?;
    create!(PageSubscriber::factory() { status_page_id: page.id, email: "bob@example.com" }).await?;
    let elsewhere = PageSubscriber::factory().create().await?;
    let url = format!("/status-pages/{}/subscribers", page.id);

    app.get(&url).acting_as(&viewer).await.assert_forbidden();
    app.delete(format!("{url}/{}", ann.id))
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    let response = app.get(&url).acting_as(&admin).await;
    response
        .assert_inertia()
        .component("status-pages/Subscribers")
        .equals("count", 2)
        .has_count("subscribers.data", 2);
    response.assert_dont_see(&ann.token);
    app.get(format!("{url}?search=ann"))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("subscribers.data", 1)
        .equals("subscribers.data.0.email", "ann@example.com");

    app.delete(format!("{url}/{}", elsewhere.id))
        .acting_as(&admin)
        .await
        .assert_not_found();
    app.delete(format!("{url}/{}", ann.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert_eq!(page_subscribers::count(&page).await?, 1);

    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("status_page.subscriber_removed"))
        .first_or_fail()
        .await?;
    assert_eq!(entry.subject_name.as_deref(), Some("Acme"));
    assert!(!entry.context.to_string().contains("ann@"));

    Ok(())
}

#[laravel::test]
async fn an_address_nobody_confirms_is_forgotten(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let page = page().await?;
    create!(PageSubscriber::factory().unconfirmed() { status_page_id: page.id }).await?;
    create!(PageSubscriber::factory() { status_page_id: page.id, email: "stays@example.com" }).await?;

    app.travel(47.hours());
    retention::prune().await?;
    app.assert_database_count("page_subscribers", 2).await;

    app.travel(2.hours());
    retention::prune().await?;
    assert_eq!(
        PageSubscriber::query().first_or_fail().await?.email,
        "stays@example.com"
    );
    app.assert_database_count("page_subscribers", 1).await;

    Ok(())
}
