use app::models::{Frequency, Label, MaintenanceWindow, Monitor, MonitorGroup, Recurrence, Selector, Tag, User};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, civil};

async fn monitor(name: &str, group: Option<&MonitorGroup>) -> laravel::Result<Monitor> {
    create!(Monitor::factory() { name: name, group_id: group.map(|group| group.id) }).await
}

/// A window that is over, or in progress.
async fn window(title: &str, is_past: bool, monitors: &[Monitor]) -> laravel::Result<MaintenanceWindow> {
    let ends_at = if is_past {
        laravel::now().minus(1.hour())
    } else {
        laravel::now().plus(1.hour())
    };
    let window = create!(MaintenanceWindow::factory() {
        title: title,
        starts_at: laravel::now().minus(2.hours()).timestamp(),
        ends_at: ends_at.timestamp(),
        all_monitors: false,
    })
    .await?;
    window.monitors().attach(monitors).await?;

    Ok(window)
}

fn following(tag: &Tag) -> Selector {
    Selector {
        tags: Some(vec![Label {
            id: tag.id,
            name: tag.name.clone(),
        }]),
        ..Selector::default()
    }
}

#[laravel::test]
async fn a_window_over_many_monitors_is_counted_and_names_them_when_asked(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let globex = create!(MonitorGroup::factory() { name: "Globex" }).await?;
    let mut many = vec![monitor("Loose", None).await?];
    for index in 0..6 {
        let group = if index < 4 { &acme } else { &globex };
        many.push(monitor(&format!("Site {index}"), Some(group)).await?);
    }
    let big = window("Big", false, &many).await?;

    app.get("/maintenance")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("windows.0.chosen", json!({ "monitors": 7, "groups": 2, "names": [] }));
    let named = app
        .get(format!("/maintenance/{}/monitors", big.id))
        .acting_as(&viewer)
        .await
        .assert_ok()
        .json();
    assert_eq!(named.as_array().unwrap().len(), 7);
    assert_eq!(named[0]["name"], "Loose");
    assert_eq!(named[0]["group"], json!(null));
    assert_eq!(named[1]["group"], "Acme");

    big.monitors().sync(&[many[2].id, many[0].id]).await?;
    app.get("/maintenance")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals(
            "windows.0.chosen",
            json!({ "monitors": 2, "groups": 1, "names": ["Loose", "Site 1"] }),
        );

    Ok(())
}

#[laravel::test]
async fn past_windows_are_folded_and_come_a_page_at_a_time(app: Application) -> laravel::Result<()> {
    app.travel_to("2027-06-01T12:00:00Z".parse::<Timestamp>()?);
    let admin = User::factory().create().await?;
    for index in 0..29 {
        window(&format!("Deploy {index}"), true, &[]).await?;
    }
    window("Now", false, &[]).await?;
    // Its end lies in its recurrence, not in the columns a query can filter on.
    let series = |title: &'static str, until: Option<civil::Date>| {
        create!(MaintenanceWindow::factory() {
            title: title,
            starts_at: "2027-01-01T02:00:00Z".parse::<Timestamp>().unwrap(),
            ends_at: "2027-01-01T03:00:00Z".parse::<Timestamp>().unwrap(),
            recurrence: Some(Recurrence {
                frequency: Frequency::Daily,
                start_time: civil::time(2, 0, 0, 0),
                duration_minutes: 60,
                timezone: "UTC".into(),
                until,
            }),
        })
    };
    series("Ended series", Some(civil::date(2027, 2, 1))).await?;
    series("Nightly", None).await?;

    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("windows", 2)
        .equals("past", json!(null))
        .equals("past_count", 30);
    let first = app
        .get("/maintenance?past=true&search=e")
        .acting_as(&admin)
        .await
        .assert_inertia();
    first.has_count("past.data", 25);
    let next = first.prop("past.next_page_url").unwrap().as_str().unwrap().to_string();
    assert!(next.contains("past=true") && next.contains("search=e"), "{next}");
    app.get(&next)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("past.data", 5)
        .equals("past.data.4.title", "Ended series");

    Ok(())
}

#[laravel::test]
async fn windows_are_found_by_title_and_by_what_they_cover(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let group = create!(MonitorGroup::factory() { name: "Initech" }).await?;
    let tag = create!(Tag::factory() { name: "acme" }).await?;
    let shop = monitor("Shop", Some(&group)).await?;
    let blog = monitor("Blog_1", None).await?;
    blog.tags().attach(&tag).await?;
    window("Database", false, std::slice::from_ref(&shop)).await?;
    window("Old database", true, &[shop]).await?;
    for (title, is_past) in [("Deploy", false), ("Old deploy", true)] {
        let mut window = window(title, is_past, &[]).await?;
        laravel::model::update!(window {
            selector: Some(following(&tag))
        })
        .await?;
    }
    create!(MaintenanceWindow::factory().covering_all() { title: "Everything" }).await?;

    let searches: [(&str, &[&str], i64); 8] = [
        ("DATABASE", &["Database"], 1),
        ("shop", &["Database", "Everything"], 1),
        ("initech", &["Database", "Everything"], 1),
        ("acme", &["Deploy"], 1),
        // What an ended window covered through its tag is not known.
        ("blog", &["Deploy", "Everything"], 0),
        ("g_1", &["Deploy", "Everything"], 0),
        ("%25", &[], 0),
        ("nothing", &[], 0),
    ];

    for (term, expected, past) in searches {
        let page = app
            .get(format!("/maintenance?search={term}"))
            .acting_as(&admin)
            .await
            .assert_inertia();
        page.equals("past_count", past);
        let mut titles: Vec<&str> = page
            .prop("windows")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|window| window["title"].as_str().unwrap())
            .collect();
        titles.sort_unstable();
        assert_eq!(titles, expected, "{term}");
    }

    Ok(())
}

#[laravel::test]
async fn the_form_opens_with_the_labels_in_its_address(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let group = create!(MonitorGroup::factory() { name: "Initech" }).await?;
    let (acme, globex) = (
        create!(Tag::factory() { name: "acme" }).await?,
        create!(Tag::factory() { name: "globex" }).await?,
    );
    let shop = monitor("Shop", None).await?;
    let unknown = Uuid::nil();

    app.get(format!(
        "/maintenance/create?group={}&tag={}&tag={unknown}&tag=nonsense&tag={}&environment={unknown}&monitors={}",
        group.id, acme.id, globex.id, shop.id
    ))
    .acting_as(&admin)
    .await
    .assert_inertia()
    .equals("window.selector.groups.0.name", "Initech")
    .has_count("window.selector.tags", 2)
    .equals("window.selector.environments", json!(null))
    .equals("window.monitor_ids", json!([shop.id]));
    app.get(format!("/maintenance/create?tag={unknown}&monitors={}", shop.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("window.selector", json!(null))
        .equals("window.monitor_ids", json!([shop.id]));

    Ok(())
}
