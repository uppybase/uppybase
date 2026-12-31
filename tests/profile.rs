use app::models::{Clock, Invitation, MonitorGroup, MonitorSort, Role, StartPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn viewers_reach_their_profile(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/settings/profile")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("settings/Profile")
        .equals("auth.user.email", viewer.email.as_str());
    app.get("/settings/profile").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn people_change_their_name_and_email(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.put("/settings/profile")
        .acting_as(&viewer)
        .json(json!({ "name": "Taylor", "email": "Taylor@Example.com" }))
        .await
        .assert_redirect_to("/settings/profile");

    let viewer = User::find_or_fail(viewer.id).await?;
    assert_eq!(viewer.name, "Taylor");
    assert_eq!(viewer.email, "taylor@example.com");
    assert_eq!(viewer.role, Role::Viewer);

    Ok(())
}

#[laravel::test]
async fn an_email_someone_else_uses_is_rejected(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { name: "Abigail", email: "abigail@example.com" }).await?;
    create!(User::factory() { email: "taken@example.com" }).await?;

    app.put("/settings/profile")
        .acting_as(&user)
        .json(json!({ "name": "Abigail", "email": "TAKEN@example.com" }))
        .await
        .assert_invalid(&["email"]);

    app.put("/settings/profile")
        .acting_as(&user)
        .json(json!({ "name": "", "email": "not-an-email" }))
        .await
        .assert_invalid(&["name", "email"]);

    app.put("/settings/profile")
        .acting_as(&user)
        .json(json!({ "name": "Abby", "email": "abigail@example.com" }))
        .await
        .assert_redirect_to("/settings/profile");

    assert_eq!(User::find_or_fail(user.id).await?.email, "abigail@example.com");

    Ok(())
}

#[laravel::test]
async fn taking_an_invited_address_drops_its_invitation(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    create!(Invitation {
        email: "new@example.com",
        role: Role::Viewer,
        token_hash: Invitation::hash("open"),
        expires_at: laravel::now().plus(1.day()),
    })
    .await?;

    app.put("/settings/profile")
        .acting_as(&user)
        .json(json!({ "name": user.name, "email": "new@example.com" }))
        .await
        .assert_redirect_to("/settings/profile");

    app.assert_database_count("invitations", 0).await;

    Ok(())
}

#[laravel::test]
async fn changing_the_password_needs_the_current_one(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory().viewer() { password: "old-password" }).await?;

    app.put("/settings/security/password")
        .acting_as(&user)
        .json(json!({
            "current_password": "wrong-password",
            "password": "new-password",
            "password_confirmation": "new-password",
        }))
        .await
        .assert_invalid(&["current_password"]);

    app.put("/settings/security/password")
        .acting_as(&user)
        .json(json!({
            "current_password": "old-password",
            "password": "new-password",
            "password_confirmation": "different",
        }))
        .await
        .assert_invalid(&["password"]);

    app.put("/settings/security/password")
        .acting_as(&user)
        .json(json!({
            "current_password": "old-password",
            "password": "new-password",
            "password_confirmation": "new-password",
        }))
        .await
        .assert_redirect_to("/settings/security");

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "old-password")])
        .await
        .assert_guest();
    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "new-password")])
        .await
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn people_choose_the_time_zone_and_clock_their_times_are_shown_in(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let other = User::factory().create().await?;

    app.get("/settings/profile")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("auth.user.timezone", json!(null))
        .equals("auth.user.clock", "auto");

    app.put("/settings/profile/display")
        .acting_as(&viewer)
        .from("/settings/profile")
        .json(json!({ "timezone": "Europe/Amsterdam", "clock": "24h", "start_page": "monitors" }))
        .await
        .assert_redirect_to("/settings/profile");

    let viewer = User::find_or_fail(viewer.id).await?;
    app.get("/settings/profile")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("auth.user.timezone", "Europe/Amsterdam")
        .equals("auth.user.clock", "24h")
        .equals("auth.user.start_page", "monitors");
    assert_eq!(User::find_or_fail(other.id).await?.clock, Clock::Auto);
    assert_eq!(User::find_or_fail(other.id).await?.start_page, StartPage::Dashboard);

    // An empty time zone goes back to following the device.
    app.put("/settings/profile/display")
        .acting_as(&viewer)
        .from("/settings/profile")
        .json(json!({ "timezone": "", "clock": "12h", "start_page": "dashboard" }))
        .await
        .assert_redirect_to("/settings/profile");

    let viewer = User::find_or_fail(viewer.id).await?;
    assert_eq!(viewer.timezone, None);
    assert_eq!(viewer.clock, Clock::Twelve);

    app.put("/settings/profile/display")
        .acting_as(&viewer)
        .json(json!({ "timezone": "Mars/Olympus", "clock": "24h", "start_page": "monitors" }))
        .await
        .assert_invalid(&["timezone"]);
    app.put("/settings/profile/display")
        .json(json!({ "clock": "24h" }))
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn the_list_of_monitors_is_remembered_as_each_person_left_it(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let other = User::factory().create().await?;
    let group = MonitorGroup::factory().create().await?;
    let gone = "01a23667-f4a3-79b4-9c4d-36eaba60ccf6";
    let none = "00000000-0000-0000-0000-000000000000";
    let choose = async |body: serde_json::Value| {
        app.put("/settings/profile/monitor-list")
            .acting_as(&viewer)
            .json(body)
            .await
            .assert_no_content();
    };

    choose(json!({ "sort": "uptime" })).await;
    choose(json!({ "groups": [
        { "id": group.id, "is_open": false },
        { "id": null, "is_open": true },
        { "id": gone, "is_open": true },
    ] }))
    .await;

    let viewer = User::find_or_fail(viewer.id).await?;
    app.get("/monitors").acting_as(&viewer).await.assert_inertia().equals(
        "preferences",
        json!({ "sort": "uptime", "groups": { group.id.to_string(): false, none: true } }),
    );
    app.get("/monitors")
        .acting_as(&other)
        .await
        .assert_inertia()
        .equals("preferences", json!({ "sort": null, "groups": {} }));

    choose(json!({ "groups": [{ "id": group.id, "is_open": null }] })).await;
    let list = User::find_or_fail(viewer.id).await?.monitor_list.unwrap();
    assert_eq!(list.sort, Some(MonitorSort::Uptime));
    assert_eq!(list.groups.len(), 1);

    Ok(())
}
