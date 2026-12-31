use app::actions::installation;
use app::actions::takeover::{Kind, Progress};
use app::models::{ActorKind, ApiAccess, ApiKey, LogEntry, Role, User};
use laravel::hash;
use laravel::model::create;
use laravel::storage;
use laravel::testing::prelude::*;

const QUESTION: &str = "Password for the new admin";
const PASSWORD: &str = "correct-horse-battery";
const NEW_ADMIN: &str = "admin:create --email Taylor@Example.com --name Taylor";
const NEW_KEY: &str = "api-key:create Terraform --access write --lifetime 90_days";

#[laravel::test]
async fn a_command_creates_the_first_admin_and_closes_setup(app: Application) -> laravel::Result<()> {
    app.command(NEW_ADMIN)
        .expects_password(QUESTION, PASSWORD)
        .await
        .assert_successful()
        .assert_output_missing(PASSWORD)
        .assert_error_output_missing(PASSWORD);

    let admin = User::query().first_or_fail().await?;
    assert_eq!(
        (admin.name.as_str(), admin.email.as_str()),
        ("Taylor", "taylor@example.com")
    );
    assert_eq!(admin.role, Role::Admin);

    app.get("/setup").await.assert_redirect_to("/login");
    app.post("/setup")
        .form([
            ("name", "Intruder"),
            ("email", "intruder@example.com"),
            ("password", PASSWORD),
            ("password_confirmation", PASSWORD),
        ])
        .await
        .assert_redirect_to("/login");
    app.assert_database_count("users", 1).await;

    app.post("/login")
        .form([("email", "taylor@example.com"), ("password", PASSWORD)])
        .await
        .assert_authenticated_as(&admin);

    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("user.admin_created"))
        .first_or_fail()
        .await?;
    assert_eq!(entry.actor_kind, ActorKind::System);
    assert_eq!(entry.subject_id, Some(admin.id));

    Ok(())
}

#[laravel::test]
async fn an_existing_admin_keeps_their_password(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { email: "taylor@example.com", password: "their-own-password" }).await?;

    app.command(NEW_ADMIN)
        .await
        .assert_successful()
        .assert_error_output_contains("is an admin already");

    let after = User::find_or_fail(admin.id).await?;
    assert!(hash::check("their-own-password", &after.password).await);
    assert_eq!(after.name, admin.name);
    app.assert_database_count("users", 1).await;

    Ok(())
}

#[laravel::test]
async fn a_viewer_is_not_promoted(app: Application) -> laravel::Result<()> {
    let viewer = create!(User::factory().viewer() { email: "taylor@example.com" }).await?;

    app.command(NEW_ADMIN)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("is a viewer");

    assert_eq!(User::find_or_fail(viewer.id).await?.role, Role::Viewer);

    Ok(())
}

#[laravel::test]
async fn first_does_nothing_once_someone_has_an_account(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.command(&format!("{NEW_ADMIN} --first")).await.assert_successful();
    app.assert_database_count("users", 1).await;

    app.command(NEW_ADMIN)
        .expects_password(QUESTION, PASSWORD)
        .await
        .assert_successful();
    app.assert_database_count("users", 2).await;

    Ok(())
}

#[laravel::test]
async fn an_admin_needs_a_real_address_and_a_good_password(app: Application) -> laravel::Result<()> {
    app.command("admin:create --email nope")
        .expects_password(QUESTION, PASSWORD)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("email");
    app.command(NEW_ADMIN)
        .expects_password(QUESTION, "short")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("password");
    // A script that forgot the password hears which variable to set.
    app.command(NEW_ADMIN)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("UPPYBASE_ADMIN_PASSWORD");

    app.assert_database_count("users", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_command_creates_a_team_key_and_prints_only_its_token(app: Application) -> laravel::Result<()> {
    let created = app.command(NEW_KEY).await;
    created.assert_successful();
    let token = created.output().trim_end().to_owned();

    let key = ApiKey::query().first_or_fail().await?;
    assert_eq!(key.token_hash, ApiKey::hash(&token));
    assert_eq!(created.output(), format!("{token}\n"));
    created.assert_error_output_missing(&token);
    assert!(key.is_team());
    assert_eq!((key.name.as_str(), key.access), ("Terraform", ApiAccess::Write));
    let expires_at = key.expires_at.expect("a 90 day key expires");
    assert!(expires_at > laravel::now().plus(89.days()).timestamp());

    app.post("/api/v1/groups")
        .token(&token)
        .json(json!({ "name": "Acme" }))
        .await
        .assert_created();

    let entry = LogEntry::query()
        .filter(LogEntry::event.eq("api_key.created"))
        .first_or_fail()
        .await?;
    assert_eq!(entry.actor_kind, ActorKind::System);
    assert!(!entry.context.to_string().contains(&token));

    Ok(())
}

#[laravel::test]
async fn a_key_that_exists_is_left_alone(app: Application) -> laravel::Result<()> {
    app.command(NEW_KEY).await.assert_successful();

    app.command(NEW_KEY)
        .await
        .assert_exit_code(1)
        .assert_output_missing("uppy_");
    app.command(&format!("{NEW_KEY} --if-missing"))
        .await
        .assert_successful()
        .assert_output_missing("uppy_");
    app.command("api-key:create Terraform --access read --lifetime never --if-missing")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("other access");
    app.assert_database_count("api_keys", 1).await;

    app.travel(91.days());
    app.command(&format!("{NEW_KEY} --if-missing"))
        .await
        .assert_successful()
        .assert_output_contains("uppy_");

    Ok(())
}

#[laravel::test]
async fn a_personal_key_with_the_same_name_does_not_count(app: Application) -> laravel::Result<()> {
    create!(ApiKey {
        user: &User::factory().create().await?,
        name: "Terraform",
        token_hash: ApiKey::hash("uppy_theirs"),
        token_prefix: "uppy_their",
    })
    .await?;

    app.command(&format!("{NEW_KEY} --if-missing"))
        .await
        .assert_successful()
        .assert_output_contains("uppy_");

    Ok(())
}

#[laravel::test]
async fn nothing_is_made_on_a_server_that_only_holds_a_copy(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "old@example.com" }).await?;

    installation::stand_by().await?;
    for command in [NEW_ADMIN, NEW_KEY] {
        app.command(command)
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("on standby");
    }

    installation::retire(None).await?;
    for command in [NEW_ADMIN, NEW_KEY] {
        app.command(command)
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("retired");
    }

    // Running a script again is no reason to fail where there is nothing to do.
    app.command("admin:create --email old@example.com")
        .await
        .assert_successful();
    app.assert_database_count("users", 1).await;
    app.assert_database_count("api_keys", 0).await;

    Ok(())
}

#[laravel::test]
async fn nothing_is_made_while_a_copy_comes_in(app: Application) -> laravel::Result<()> {
    let _storage = storage::fake("local")?;
    Progress::begin(Kind::Copy).await?;

    for command in [NEW_ADMIN, NEW_KEY] {
        app.command(command)
            .await
            .assert_exit_code(1)
            .assert_error_output_contains("copying");
    }
    app.command(&format!("{NEW_ADMIN} --first")).await.assert_successful();
    app.assert_database_count("users", 0).await;

    Ok(())
}
