//! The status pages of a configuration that is sent as a whole.

mod support;

use app::jobs::ForgetStatusPages;
use app::models::{
    GroupOffboarding, MailSettings, MonitorGroup, PageService, PageServiceRole, PageSubscriber, StatusPage,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{Client, actions, changes, document, paths, ping};

const DOMAIN: &str = "status.example.com";

async fn page(key: &str) -> laravel::Result<StatusPage> {
    StatusPage::query()
        .filter(StatusPage::key.eq(key))
        .first_or_fail()
        .await
}

fn plain(key: &str) -> Value {
    json!({ "key": key, "name": key, "slug": key })
}

fn with_pages(pages: Value) -> Value {
    document(json!({
        "monitors": [ping("web"), ping("db"), ping("mail")],
        "services": [
            { "key": "shop", "name": "Shop", "roles": [
                { "kind": "front_door", "monitors": [{ "key": "web" }] },
                { "kind": "database", "name": "Orders", "monitors": [{ "key": "db" }] },
            ] },
        ],
        "status_pages": pages,
    }))
}

fn full() -> Value {
    json!({
        "key": "acme", "name": "Example status", "slug": "Example-Status", "description": "How we are doing",
        "monitors": ["mail", "web"],
        "services": [{ "key": "shop", "public_name": "Our shop", "roles": [
            { "kind": "database", "name": "Orders", "public_name": "Checkout" },
            { "kind": "front_door" },
        ] }],
        "custom_domain": "Status.Example.com", "logo_url": "https://example.com/logo.png", "theme": "dark",
        "footer_text": "Example Ltd", "outage_mails_enabled": true, "published": true,
    })
}

fn fields<'a>(answer: &'a Value, key: &str) -> Vec<&'a str> {
    let changes = changes(answer, key).as_array().unwrap();

    changes.iter().map(|change| change["field"].as_str().unwrap()).collect()
}

#[laravel::test]
async fn a_page_shows_what_the_same_document_makes(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let applied = client.settle(&with_pages(json!([full(), plain("empty")]))).await;
    assert_eq!(fields(&applied, "empty"), ["name", "slug"]);
    assert_eq!(
        changes(&applied, "acme").as_array().unwrap().last().unwrap(),
        &json!({ "field": "services", "from": null, "to": [{ "key": "shop", "public_name": "Our shop", "roles": [
            { "kind": "database", "name": "Orders", "public_name": "Checkout" },
            { "kind": "front_door", "name": "Front door", "public_name": null },
        ] }] })
    );

    let made = page("acme").await?;
    assert_eq!(
        (made.slug.as_str(), made.custom_domain.as_deref()),
        ("example-status", Some(DOMAIN))
    );
    let placed: Vec<String> = made.placed_monitors().await?.iter().map(|it| it.name.clone()).collect();
    assert_eq!(placed, ["mail", "web"]);
    app.get("/status/example-status")
        .await
        .assert_ok()
        .assert_see("Our shop")
        .assert_see("Checkout");
    app.get("/status/empty").await.assert_not_found();
    assert!(!page("empty").await?.published);

    // Leaving things out goes back to the default, except for whether it is published...
    let applied = client
        .settle(&with_pages(
            json!([{ "key": "acme", "name": "Example status", "slug": "example-status" }, plain("empty")]),
        ))
        .await;
    assert_eq!(
        fields(&applied, "acme"),
        [
            "description",
            "custom_domain",
            "logo_url",
            "theme",
            "footer_text",
            "outage_mails_enabled",
            "monitors",
            "services"
        ]
    );
    assert!(page("acme").await?.published);
    assert_eq!(PageService::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_page_follows_the_roles_of_its_service(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut both = with_pages(json!([full()]));
    client.apply(&both).await;

    // A role by another name is another role, also to the page that shows it...
    both["services"][0]["roles"][1]["name"] = json!("Sales");
    let refusal = client.refused(422, "invalid_document", &both).await;
    assert_eq!(paths(&refusal), ["status_pages[0].services[0].roles[0]"]);

    both["status_pages"][0]["services"][0]["roles"][0]["name"] = json!("Sales");
    let applied = client.settle(&both).await;
    assert_eq!(actions(&applied), [("shop", "update"), ("acme", "update")]);
    assert_eq!(changes(&applied, "acme")[0]["from"][0]["roles"][0]["name"], "Orders");
    assert_eq!(changes(&applied, "acme")[0]["to"][0]["roles"][0]["name"], "Sales");
    assert_eq!(PageServiceRole::query().count().await?, 2);

    // The page alone finds the roles that are there...
    let alone = document(json!({ "status_pages": [full()] }));
    let refusal = client.refused(422, "invalid_document", &alone).await;
    assert_eq!(paths(&refusal), ["status_pages[0].services[0].roles[0]"]);
    let alone = document(json!({ "status_pages": [both["status_pages"][0]] }));
    assert_eq!(client.apply(&alone).await["changed"], false);

    Ok(())
}

#[laravel::test]
async fn an_address_belongs_to_one_page(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut a = plain("a");
    a["custom_domain"] = json!(DOMAIN);
    client.apply(&with_pages(json!([a, plain("b")]))).await;

    let swapped = with_pages(json!([
        { "key": "a", "name": "a", "slug": "b" },
        { "key": "b", "name": "b", "slug": "a", "custom_domain": DOMAIN },
    ]));
    let refusal = client.refused(409, "conflict", &swapped).await;
    assert_eq!(
        paths(&refusal),
        [
            "status_pages[0].slug",
            "status_pages[1].slug",
            "status_pages[1].custom_domain"
        ]
    );
    assert_eq!(
        refusal["errors"][0]["message"],
        "The status page \"b\" has this already. To swap it, do it in two runs."
    );

    let wrong = with_pages(json!([
        { "key": "c", "name": "c", "slug": "c--d", "custom_domain": "https://example.com" },
        { "key": "d", "name": "d", "slug": "d", "logo_url": "http://example.com/logo.png", "monitors": ["web", "web", "x"] },
        { "key": "e", "name": "e", "slug": "d", "custom_domain": "localhost", "services": [{ "key": "nothing" }, { "key": "shop", "roles": [{ "kind": "cache" }] }] },
    ]));
    let refusal = client.refused(422, "invalid_document", &wrong).await;
    let mut found = paths(&refusal);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            "status_pages[0].custom_domain",
            "status_pages[0].slug",
            "status_pages[1].logo_url",
            "status_pages[2].custom_domain",
        ]
    );
    let wrong = with_pages(json!([
        { "key": "d", "name": "d", "slug": "d", "monitors": ["web", "web", "x"] },
        { "key": "e", "name": "e", "slug": "d", "services": [{ "key": "nothing" }] },
        { "key": "f", "name": "f", "slug": "f", "services": [{ "key": "shop", "roles": [{ "kind": "cache" }] }] },
    ]));
    let refusal = client.refused(422, "invalid_document", &wrong).await;
    assert_eq!(
        paths(&refusal),
        [
            "status_pages[0].monitors[1]",
            "status_pages[0].monitors[2]",
            "status_pages[1].slug",
            "status_pages[1].services[0].key",
            "status_pages[2].services[0].roles[0]",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn what_visitors_see_changes_at_once(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let client = Client::new(&app).await?;
    client.apply(&with_pages(json!([full()]))).await;
    queue.assert_pushed::<ForgetStatusPages>();
    app.get("/")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_see("Our shop");

    let mut other = full();
    other["services"][0]["public_name"] = json!("The store");
    client.apply(&with_pages(json!([other]))).await;
    app.get("/")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_see("The store");

    other["custom_domain"] = json!("other.example.com");
    client.apply(&with_pages(json!([other]))).await;
    app.get("/").header("host", "other.example.com").await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_worker_forgets_the_pages_when_it_did_not_come_to_that(app: Application) -> laravel::Result<()> {
    create!(StatusPage::factory() { custom_domain: "other.example.com" }).await?;
    app.get("/").header("host", "other.example.com").await.assert_ok();

    // Written behind the back of the listeners, as in a transaction that is not over...
    update!(StatusPage::query() { custom_domain: DOMAIN }).await?;
    ForgetStatusPages.dispatch_sync().await?;
    app.get("/").header("host", DOMAIN).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn subscriptions_need_mail_when_they_are_turned_on(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut asking = plain("a");
    asking["subscriptions_enabled"] = json!(true);
    let asking = with_pages(json!([asking]));
    let refusal = client.refused(422, "invalid_document", &asking).await;
    assert_eq!(paths(&refusal), ["status_pages[0].subscriptions_enabled"]);

    MailSettings::factory().create().await?;
    client.settle(&asking).await;
    app.assert_database_has("log_entries", json!({ "event": "status_page.subscriptions_enabled" }))
        .await;

    // Later on the mail settings may go away...
    MailSettings::query().delete().await?;
    let mut renamed = asking.clone();
    renamed["status_pages"][0]["name"] = json!("Another name");
    assert_eq!(client.apply(&renamed).await["changed"], true);

    Ok(())
}

#[laravel::test]
async fn a_page_that_is_gone_is_taken_offline_and_comes_back(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut offline = plain("offline");
    offline["published"] = json!(false);
    let all = with_pages(json!([full(), offline, plain("stays")]));
    client.apply(&all).await;
    let mut without = with_pages(json!([plain("stays")]));
    without["options"] = json!({ "prune": "pause" });

    let applied = client.apply(&without).await;
    assert_eq!(actions(&applied), [("acme", "unpublish"), ("offline", "orphaned")]);
    assert_eq!(applied["summary"]["prune"], 1);
    let gone = page("acme").await?;
    assert!(!gone.published && gone.pruned_at.is_some());
    app.get("/status/example-status").await.assert_not_found();
    let again = client.apply(&without).await;
    assert_eq!(
        (&again["changed"], actions(&again)[0]),
        (&json!(false), ("acme", "pruned_before"))
    );

    // It comes back without a word about it, and one that says it should be offline stays that way...
    let mut silent = full();
    silent.as_object_mut().unwrap().remove("published");
    let applied = client
        .settle(&with_pages(json!([silent, plain("offline"), plain("stays")])))
        .await;
    assert_eq!(actions(&applied), [("acme", "update")]);
    assert_eq!(fields(&applied, "acme"), ["published"]);
    assert!(page("acme").await?.published && page("acme").await?.pruned_at.is_none());

    // Whoever publishes it or takes it offline decides from then on...
    client.apply(&without).await;
    let id = page("acme").await?.id;
    let form = json!({ "name": "Example status", "slug": "example-status", "published": false });
    app.put(format!("/api/v1/status-pages/{id}"))
        .token(&client.write)
        .json(&form)
        .await
        .assert_ok();
    assert!(page("acme").await?.pruned_at.is_none());

    Ok(())
}

#[laravel::test]
async fn taking_an_offboarding_back_leaves_no_mark_of_a_configuration(_app: Application) -> laravel::Result<()> {
    let group = create!(MonitorGroup::factory() {}).await?;
    let gone = create!(StatusPage::factory().unpublished() { pruned_at: laravel::now() }).await?;
    create!(GroupOffboarding {
        group_id: group.id,
        monitor_ids: vec![],
        status_page_ids: vec![gone.id]
    })
    .await?;

    app::actions::offboarding::take_back(&group).await?;
    let back = StatusPage::find_or_fail(gone.id).await?;
    assert!(back.published && back.pruned_at.is_none());

    Ok(())
}

#[laravel::test]
async fn deleting_a_page_says_how_many_subscribers_go_with_it(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&with_pages(json!([full(), plain("a"), plain("b")]))).await;
    for name in ["ann", "ben"] {
        let email = format!("{name}@example.com");
        create!(PageSubscriber::factory() { status_page_id: page("acme").await?.id, email }).await?;
    }
    create!(PageSubscriber::factory().unconfirmed() { status_page_id: page("b").await?.id }).await?;

    let mut without = with_pages(json!([plain("a")]));
    without["options"] = json!({ "prune": "delete" });
    let preview = client.preview(&without).await;
    assert_eq!(actions(&preview), [("acme", "delete"), ("b", "delete")]);
    assert_eq!(
        preview["warnings"],
        json!([{
            "code": "subscribers_removed", "kind": "status_page", "key": "acme",
            "message": "Deleting Example status also removes its 2 subscribers, who have to subscribe again.",
        }])
    );
    assert_eq!(client.apply(&without).await["warnings"], preview["warnings"]);
    assert_eq!(StatusPage::query().count().await?, 1);

    // What a page shows is kept for as long as the page is...
    client.apply(&with_pages(json!([full()]))).await;
    let mut nothing = document(json!({ "monitors": [], "services": [] }));
    nothing["options"] = json!({ "prune": "delete", "allow_empty": ["monitors", "services"] });
    let applied = client.apply(&nothing).await;
    let expected = [
        ("db", "keep"),
        ("mail", "keep"),
        ("web", "keep"),
        ("shop", "keep"),
        ("a", "orphaned"),
        ("acme", "orphaned"),
    ];
    assert_eq!(actions(&applied), expected);

    Ok(())
}
