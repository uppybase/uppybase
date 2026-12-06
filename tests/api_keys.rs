use app::actions::api_keys;
use app::mail::ApiKeyExpiring;
use app::models::{ApiAccess, ApiKey, Monitor, Role, User};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

async fn personal_key(user: &User, access: ApiAccess) -> laravel::Result<(ApiKey, String)> {
    let token = ApiKey::generate_token();
    let key = create!(ApiKey {
        user_id: user.id,
        created_by_id: user.id,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok((key, token))
}

async fn team_key(creator: &User, access: ApiAccess) -> laravel::Result<(ApiKey, String)> {
    let token = ApiKey::generate_token();
    let key = create!(ApiKey {
        user_id: None::<laravel::str::Uuid>,
        created_by_id: creator.id,
        name: "Terraform",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
    })
    .await?;

    Ok((key, token))
}

fn new_key(owner: &str, access: &str, lifetime: &str) -> serde_json::Value {
    json!({ "name": "Terraform", "owner": owner, "access": access, "lifetime": lifetime })
}

#[laravel::test]
async fn a_user_creates_a_personal_key_and_sees_the_token_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/settings/api-keys")
        .acting_as(&user)
        .json(new_key("personal", "read", "30_days"))
        .await
        .assert_redirect_to("/settings/api-keys");

    let key = ApiKey::query().first_or_fail().await?;
    assert_eq!(key.name, "Terraform");
    assert_eq!(key.user_id, Some(user.id));
    assert_eq!(key.created_by_id, Some(user.id));
    assert_eq!(key.access, ApiAccess::Read);
    assert_eq!(key.token_hash.len(), 64);
    assert!(key.token_prefix.starts_with("uppy_"));
    let expires_at = key.expires_at.expect("a 30 day key expires");
    assert!(expires_at > laravel::now().plus(29.days()).timestamp());
    assert!(expires_at < laravel::now().plus(31.days()).timestamp());

    app.get("/settings/api-keys")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("settings/ApiKeys")
        .has_count("personal_keys", 1)
        .equals("personal_keys.0.name", "Terraform")
        .missing("personal_keys.0.token_hash");

    Ok(())
}

#[laravel::test]
async fn an_admin_creates_a_team_key_that_never_expires(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/settings/api-keys")
        .acting_as(&admin)
        .json(new_key("team", "write", "never"))
        .await
        .assert_redirect_to("/settings/api-keys");

    let key = ApiKey::query().first_or_fail().await?;
    assert!(key.is_team());
    assert_eq!(key.created_by_id, Some(admin.id));
    assert_eq!(key.access, ApiAccess::Write);
    assert!(key.expires_at.is_none());

    app.get("/settings/api-keys")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("personal_keys", 0)
        .has_count("team_keys", 1)
        .equals("team_keys.0.created_by.name", admin.name.as_str())
        .equals("can_manage_team_keys", true);

    Ok(())
}

#[laravel::test]
async fn viewers_only_create_personal_read_keys(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.post("/settings/api-keys")
        .acting_as(&viewer)
        .json(new_key("team", "read", "90_days"))
        .await
        .assert_invalid(&["owner"]);
    app.post("/settings/api-keys")
        .acting_as(&viewer)
        .json(new_key("personal", "write", "90_days"))
        .await
        .assert_invalid(&["access"]);
    app.assert_database_count("api_keys", 0).await;

    app.post("/settings/api-keys")
        .acting_as(&viewer)
        .json(new_key("personal", "read", "90_days"))
        .await
        .assert_redirect_to("/settings/api-keys");
    app.assert_database_count("api_keys", 1).await;

    Ok(())
}

#[laravel::test]
async fn viewers_do_not_see_team_keys(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    team_key(&admin, ApiAccess::Read).await?;

    app.get("/settings/api-keys")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("team_keys", 0)
        .equals("can_manage_team_keys", false);

    Ok(())
}

#[laravel::test]
async fn viewers_only_see_and_delete_their_own_personal_keys(app: Application) -> laravel::Result<()> {
    let owner = User::factory().viewer().create().await?;
    let other = User::factory().viewer().create().await?;
    let (key, _) = personal_key(&owner, ApiAccess::Write).await?;
    let url = format!("/settings/api-keys/{}", key.id);

    app.get("/settings/api-keys")
        .acting_as(&other)
        .await
        .assert_inertia()
        .has_count("personal_keys", 0);
    app.delete(&url).acting_as(&other).await.assert_not_found();
    app.assert_database_count("api_keys", 1).await;

    app.delete(&url)
        .acting_as(&owner)
        .await
        .assert_redirect_to("/settings/api-keys");
    app.assert_database_count("api_keys", 0).await;

    Ok(())
}

#[laravel::test]
async fn admins_see_and_revoke_the_personal_keys_of_others(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let owner = User::factory().viewer().create().await?;
    let (key, token) = personal_key(&owner, ApiAccess::Read).await?;
    personal_key(&admin, ApiAccess::Read).await?;

    app.get("/settings/api-keys")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("personal_keys", 1)
        .has_count("member_keys", 1)
        .equals("member_keys.0.user.name", owner.name.as_str());
    app.get("/settings/api-keys")
        .acting_as(&owner)
        .await
        .assert_inertia()
        .has_count("member_keys", 0);

    app.post(format!("/settings/api-keys/{}/rotation", key.id))
        .acting_as(&admin)
        .json(json!({ "lifetime": "never" }))
        .await
        .assert_not_found();

    app.delete(format!("/settings/api-keys/{}", key.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/api-keys");
    app.get("/api/v1/monitors").token(&token).await.assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn rotating_a_key_replaces_its_token_and_keeps_the_rest(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (mut key, old_token) = team_key(&admin, ApiAccess::Read).await?;
    update!(key {
        expires_at: Some::<Timestamp>(laravel::now().minus(1.day()).timestamp()),
        expiry_reminded_at: Some::<Timestamp>(laravel::now().minus(8.days()).timestamp()),
    })
    .await?;

    app.post(format!("/settings/api-keys/{}/rotation", key.id))
        .acting_as(&admin)
        .json(json!({ "lifetime": "1_year" }))
        .await
        .assert_redirect_to("/settings/api-keys");

    let rotated = ApiKey::find_or_fail(key.id).await?;
    assert_eq!(rotated.name, "Terraform");
    assert_eq!(rotated.access, ApiAccess::Read);
    assert_ne!(rotated.token_hash, key.token_hash);
    assert!(rotated.expires_at.expect("a year") > laravel::now().plus(364.days()).timestamp());
    assert!(rotated.expiry_reminded_at.is_none());
    app.get("/api/v1/monitors")
        .token(&old_token)
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn only_admins_rotate_team_keys_and_only_owners_rotate_personal_keys(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let (team, _) = team_key(&admin, ApiAccess::Read).await?;
    let (own, _) = personal_key(&viewer, ApiAccess::Read).await?;
    let body = json!({ "lifetime": "30_days" });

    app.post(format!("/settings/api-keys/{}/rotation", team.id))
        .acting_as(&viewer)
        .json(body.clone())
        .await
        .assert_not_found();
    app.post(format!("/settings/api-keys/{}/rotation", own.id))
        .acting_as(&viewer)
        .json(body)
        .await
        .assert_redirect_to("/settings/api-keys");

    Ok(())
}

#[laravel::test]
async fn the_people_relying_on_a_key_are_reminded_once_a_week_before_it_expires(
    _app: Application,
) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let admin = User::factory().create().await?;
    let other_admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let (mut team, _) = team_key(&admin, ApiAccess::Write).await?;
    let (mut personal, _) = personal_key(&viewer, ApiAccess::Read).await?;
    let (mut later, _) = team_key(&admin, ApiAccess::Read).await?;
    team_key(&admin, ApiAccess::Read).await?;
    update!(team {
        expires_at: Some::<Timestamp>(laravel::now().plus(3.days()).timestamp())
    })
    .await?;
    update!(personal {
        expires_at: Some::<Timestamp>(laravel::now().plus(6.days()).timestamp())
    })
    .await?;
    update!(later {
        expires_at: Some::<Timestamp>(laravel::now().plus(30.days()).timestamp())
    })
    .await?;

    api_keys::remind_expiring().await?;
    api_keys::remind_expiring().await?;

    mail.assert_queued_times::<ApiKeyExpiring>(3);
    for admin in [&admin, &other_admin] {
        mail.assert_queued_where::<ApiKeyExpiring>(|queued| queued.has_to(&admin.email) && queued.mailable().is_team);
    }
    mail.assert_queued_where::<ApiKeyExpiring>(|queued| queued.has_to(&viewer.email) && !queued.mailable().is_team);
    assert!(ApiKey::find_or_fail(later.id).await?.expiry_reminded_at.is_none());

    Ok(())
}

#[laravel::test]
async fn any_admin_deletes_a_team_key_but_a_viewer_cannot(app: Application) -> laravel::Result<()> {
    let creator = User::factory().create().await?;
    let other_admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let (key, _) = team_key(&creator, ApiAccess::Write).await?;
    let url = format!("/settings/api-keys/{}", key.id);

    app.delete(&url).acting_as(&viewer).await.assert_not_found();
    app.assert_database_count("api_keys", 1).await;

    app.delete(&url)
        .acting_as(&other_admin)
        .await
        .assert_redirect_to("/settings/api-keys");
    app.assert_database_count("api_keys", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_team_key_outlives_the_person_who_made_it(app: Application) -> laravel::Result<()> {
    let creator = User::factory().create().await?;
    User::factory().create().await?;
    let (team, team_token) = team_key(&creator, ApiAccess::Write).await?;
    let (_, personal_token) = personal_key(&creator, ApiAccess::Write).await?;

    creator.delete().await?;

    app.get("/api/v1/monitors").token(&team_token).await.assert_ok();
    app.get("/api/v1/monitors")
        .token(&personal_token)
        .await
        .assert_unauthorized();
    assert_eq!(ApiKey::find_or_fail(team.id).await?.created_by_id, None);

    Ok(())
}

#[laravel::test]
async fn a_read_key_reads_but_cannot_change_anything(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let (_, team_token) = team_key(&admin, ApiAccess::Read).await?;
    let (_, personal_token) = personal_key(&admin, ApiAccess::Read).await?;

    for token in [team_token, personal_token] {
        app.get("/api/v1/monitors").token(&token).await.assert_ok();
        app.delete(format!("/api/v1/monitors/{}", monitor.id))
            .token(&token)
            .await
            .assert_forbidden();
        app.get("/api/v1/backups").token(&token).await.assert_forbidden();
    }

    Ok(())
}

#[laravel::test]
async fn a_write_team_key_changes_things_without_an_owner(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let (_, token) = team_key(&admin, ApiAccess::Write).await?;

    app.delete(format!("/api/v1/monitors/{}", monitor.id))
        .token(&token)
        .await
        .assert_no_content();

    Ok(())
}

#[laravel::test]
async fn a_personal_key_loses_write_access_when_its_owner_becomes_a_viewer(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let (_, token) = personal_key(&user, ApiAccess::Write).await?;
    let url = format!("/api/v1/monitors/{}/pause", monitor.id);

    app.post(&url).token(&token).await.assert_successful();

    let mut user = User::find_or_fail(user.id).await?;
    update!(user { role: Role::Viewer }).await?;

    app.delete(&url).token(&token).await.assert_forbidden();
    app.get("/api/v1/monitors").token(&token).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn an_expired_key_is_rejected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (mut key, token) = team_key(&admin, ApiAccess::Write).await?;

    update!(key {
        expires_at: Some::<Timestamp>(laravel::now().minus(1.minute()).timestamp()),
    })
    .await?;

    app.get("/api/v1/monitors").token(&token).await.assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn guests_cannot_manage_keys(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/settings/api-keys").await.assert_redirect_to("/login");

    Ok(())
}
