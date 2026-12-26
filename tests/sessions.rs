use std::net::IpAddr;

use app::http::middleware::host_of;
use app::models::{StartPage, User};
use laravel::model::create;
use laravel::rate_limit::TooManyAttempts;
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_login_page_renders_once_setup_is_done(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/login").await.assert_inertia().component("auth/Login");

    Ok(())
}

#[laravel::test]
async fn users_can_log_in(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { password: "password" }).await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn a_wrong_password_is_rejected(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { password: "password" }).await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "wrong")])
        .await
        .assert_invalid(&["email"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn wrong_passwords_count_per_ipv6_network(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { password: "password" }).await?;
    let log_in = |ip: &str, password: &'static str| {
        app.post("/login")
            .with_ip(ip.parse::<IpAddr>().unwrap())
            .form([("email", user.email.as_str()), ("password", password)])
    };

    for host in 1..=5 {
        log_in(&format!("2001:db8:0:1::{host}"), "wrong")
            .await
            .assert_invalid(&["email"]);
    }

    log_in("2001:db8:0:1:ffff::1", "password")
        .await
        .assert_status(429)
        .assert_error::<TooManyAttempts>()
        .assert_guest();
    log_in("2001:db8:0:2::1", "password")
        .await
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn the_dashboard_shares_the_logged_in_user(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("dashboard/Show")
        .equals("auth.user.email", user.email.as_str())
        .missing("auth.user.password");

    Ok(())
}

#[laravel::test]
async fn users_can_log_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/logout")
        .acting_as(&user)
        .await
        .assert_redirect_to("/login")
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn signing_in_leads_to_the_start_page_a_person_chose(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { password: "password", start_page: StartPage::Monitors }).await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/monitors");

    Ok(())
}

#[laravel::test]
async fn pages_are_encrypted_in_the_history_only_where_the_browser_can(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let host = host_of(&app.config().app.url);

    // Browsers send this header on HTTPS and localhost, and leave it out on any other plain HTTP address.
    for (scheme, sec_fetch_site, is_encrypted) in
        [("http", "", false), ("http", "same-origin", true), ("https", "", true)]
    {
        let page = app
            .get(format!("{scheme}://{host}/"))
            .header("sec-fetch-site", sec_fetch_site)
            .acting_as(&user)
            .await;

        assert_eq!(
            page.assert_inertia().page().encrypt_history,
            is_encrypted,
            "{scheme} with sec-fetch-site `{sec_fetch_site}`"
        );
    }

    Ok(())
}
