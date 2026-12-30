use app::config::mail::Encryption;
use app::mail::{ResetPassword, Sender, TeamInvitation};
use app::models::{MailConfig, MailSettings, MailgunRegion, User};
use app::support::mail_providers::{MailerSendTransport, MailgunTransport, PostmarkTransport, ResendTransport};
use laravel::config::mail::Resend;
use laravel::http::client;
use laravel::mail::{self, Email, Message, Transport};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn only_admins_reach_the_mail_settings(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let form = json!({ "provider": "resend", "from_address": "a@example.com", "from_name": "A", "api_key": "re_1" });

    app.get("/settings/mail").await.assert_redirect_to("/login");

    app.get("/settings/mail").acting_as(&viewer).await.assert_forbidden();
    app.put("/settings/mail")
        .acting_as(&viewer)
        .json(&form)
        .await
        .assert_forbidden();
    app.delete("/settings/mail").acting_as(&viewer).await.assert_forbidden();
    app.post("/settings/mail/test")
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    app.assert_database_count("mail_settings", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_page_starts_from_the_env_configuration(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let from = app.config().mail.from.clone();

    app.get("/settings/mail")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("settings/Mail")
        .equals("stored", false)
        .equals("env_mailer", "log")
        .equals("settings.provider", "smtp")
        .equals("settings.from_address", from.email());

    Ok(())
}

#[laravel::test]
async fn each_provider_can_be_saved_and_its_config_is_encrypted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let cases = [
        (
            json!({ "provider": "smtp", "host": "smtp.example.com", "encryption": "tls", "username": "uppy", "password": "s3cret-value" }),
            MailConfig::Smtp {
                host: "smtp.example.com".into(),
                port: 465,
                encryption: Encryption::Tls,
                username: Some("uppy".into()),
                password: Some("s3cret-value".into()),
            },
        ),
        (
            json!({ "provider": "smtp", "host": "10.0.0.5", "port": 2525, "encryption": "none" }),
            MailConfig::Smtp {
                host: "10.0.0.5".into(),
                port: 2525,
                encryption: Encryption::Plaintext,
                username: None,
                password: None,
            },
        ),
        (
            json!({ "provider": "resend", "api_key": "re_s3cret-value" }),
            MailConfig::Resend {
                key: "re_s3cret-value".into(),
            },
        ),
        (
            json!({ "provider": "postmark", "api_key": "pm-s3cret-value" }),
            MailConfig::Postmark {
                token: "pm-s3cret-value".into(),
            },
        ),
        (
            json!({ "provider": "mailersend", "api_key": "mlsn.s3cret-value" }),
            MailConfig::MailerSend {
                key: "mlsn.s3cret-value".into(),
            },
        ),
        (
            json!({ "provider": "mailgun", "api_key": "key-s3cret-value", "domain": "MG.example.com", "region": "eu" }),
            MailConfig::Mailgun {
                key: "key-s3cret-value".into(),
                domain: "mg.example.com".into(),
                region: MailgunRegion::Eu,
            },
        ),
    ];

    for (mut form, expected) in cases {
        form["from_address"] = json!("Status@Example.com");
        form["from_name"] = json!("Acme Status");

        app.put("/settings/mail")
            .acting_as(&admin)
            .json(&form)
            .await
            .assert_redirect_to("/settings/mail");

        let settings = MailSettings::current().await?.expect("the settings are stored");
        assert_eq!(*settings.config, expected);
        assert_eq!(settings.from_address, "status@example.com");
        assert_eq!(settings.from_name, "Acme Status");

        let stored: String = laravel::db::table("mail_settings").value("config").await?.unwrap();
        assert!(!stored.contains("s3cret-value"));
    }

    app.assert_database_count("mail_settings", 1).await;

    Ok(())
}

#[laravel::test]
async fn incomplete_settings_are_rejected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sender = json!({ "from_address": "status@example.com", "from_name": "Status" });
    let cases = [
        (json!({ "provider": "smtp" }), "host"),
        (
            json!({ "provider": "smtp", "host": "https://smtp.example.com" }),
            "host",
        ),
        (json!({ "provider": "resend" }), "api_key"),
        (json!({ "provider": "mailgun", "api_key": "key-1" }), "domain"),
        (
            json!({ "provider": "mailgun", "api_key": "key-1", "domain": "mg.example.com", "region": "mars" }),
            "region",
        ),
        (json!({ "provider": "carrier-pigeon" }), "provider"),
    ];

    for (mut form, field) in cases {
        form["from_address"] = sender["from_address"].clone();
        form["from_name"] = sender["from_name"].clone();

        app.put("/settings/mail")
            .acting_as(&admin)
            .json(&form)
            .await
            .assert_invalid(&[field]);
    }

    app.put("/settings/mail")
        .acting_as(&admin)
        .json(json!({ "provider": "resend", "api_key": "re_1", "from_address": "nope", "from_name": "" }))
        .await
        .assert_invalid(&["from_address", "from_name"]);

    app.assert_database_count("mail_settings", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_blank_secret_keeps_the_stored_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;

    app.put("/settings/mail")
        .acting_as(&admin)
        .json(json!({ "provider": "postmark", "api_key": "", "from_address": "new@example.com", "from_name": "New" }))
        .await
        .assert_redirect_to("/settings/mail");

    let settings = MailSettings::current().await?.unwrap();
    assert_eq!(settings.from_address, "new@example.com");
    assert_eq!(
        *settings.config,
        MailConfig::Postmark {
            token: "pm-token".into()
        }
    );

    // Another provider's key is a different secret, so it has to be entered.
    app.put("/settings/mail")
        .acting_as(&admin)
        .json(json!({ "provider": "resend", "from_address": "new@example.com", "from_name": "New" }))
        .await
        .assert_invalid(&["api_key"]);

    Ok(())
}

#[laravel::test]
async fn a_blank_smtp_password_is_kept_until_the_username_goes(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory()
        .sending_through(MailConfig::Smtp {
            host: "smtp.example.com".into(),
            port: 587,
            encryption: Encryption::StartTls,
            username: Some("uppy".into()),
            password: Some("secret".into()),
        })
        .create()
        .await?;
    let form = |username: &str| {
        json!({
            "provider": "smtp",
            "host": "smtp.example.com",
            "username": username,
            "password": "",
            "from_address": "status@example.com",
            "from_name": "Status",
        })
    };
    let password = async || -> laravel::Result<Option<String>> {
        match &*MailSettings::current().await?.unwrap().config {
            MailConfig::Smtp { password, .. } => Ok(password.clone()),
            other => panic!("expected SMTP settings, found {other:?}"),
        }
    };

    app.put("/settings/mail")
        .acting_as(&admin)
        .json(form("uppy"))
        .await
        .assert_redirect();
    assert_eq!(password().await?.as_deref(), Some("secret"));

    app.put("/settings/mail")
        .acting_as(&admin)
        .json(form(""))
        .await
        .assert_redirect();
    assert_eq!(password().await?, None);

    Ok(())
}

#[laravel::test]
async fn the_page_never_shows_stored_secrets(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory()
        .sending_through(MailConfig::Mailgun {
            key: "key-secret".into(),
            domain: "mg.example.com".into(),
            region: MailgunRegion::Eu,
        })
        .create()
        .await?;

    app.get("/settings/mail")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_dont_see("key-secret")
        .assert_inertia()
        .equals("stored", true)
        .equals("settings.provider", "mailgun")
        .equals("settings.from_address", "status@example.com")
        .equals("settings.domain", "mg.example.com")
        .equals("settings.region", "eu")
        .equals("settings.has_api_key", true)
        .missing("settings.key")
        .missing("settings.config");

    Ok(())
}

#[laravel::test]
async fn removing_the_settings_falls_back_to_env(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;

    app.delete("/settings/mail")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/mail");

    app.assert_database_count("mail_settings", 0).await;

    let http = client::fake();
    app.post("/settings/mail/test")
        .acting_as(&admin)
        .await
        .assert_redirect();
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn the_test_email_goes_through_the_stored_provider(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { name: "Ada", email: "ada@example.com" }).await?;
    MailSettings::factory().create().await?;
    let http = client::fake().with("api.postmarkapp.com/*", json!({ "MessageID": "pm-1" }));

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .from("/settings/mail")
        .follow_redirects()
        .await
        .assert_inertia()
        .component("settings/Mail")
        .flash("toast.kind", "success")
        .flash("toast.key", "mail_test_sent")
        .flash("toast.name", "ada@example.com");

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        request.url() == "https://api.postmarkapp.com/email"
            && request.has_header("X-Postmark-Server-Token", "pm-token")
            && request.data()["From"] == "Status <status@example.com>"
            && request.data()["To"] == "Ada <ada@example.com>"
    });

    Ok(())
}

#[laravel::test]
async fn a_failed_test_email_reports_what_the_provider_said(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory().create().await?;
    let _http = client::fake().with(
        "api.postmarkapp.com/*",
        client::response()
            .status(401)
            .json(json!({ "ErrorCode": 10, "Message": "The Server Token you provided was invalid." })),
    );

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .from("/settings/mail")
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.kind", "error")
        .flash("toast.key", "mail_test_failed")
        .flash(
            "toast.detail",
            "Postmark rejected the email with HTTP 401: The Server Token you provided was invalid.",
        );

    Ok(())
}

#[laravel::test]
async fn without_stored_settings_the_log_mailer_from_env_sends(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let http = client::fake();

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .from("/settings/mail")
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "mail_test_sent");

    http.assert_nothing_sent();

    Ok(())
}

fn resend_from_env() -> Application {
    app::testing::configure()
        .with_env("MAIL_MAILER", "resend")
        .with_env("RESEND_API_KEY", "re_env")
        .with_env("MAIL_FROM_ADDRESS", "env@example.com")
        .with_env("MAIL_FROM_NAME", "Env")
        .create()
}

#[laravel::test(app = resend_from_env)]
async fn without_stored_settings_the_resend_mailer_from_env_sends(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let http = client::fake().with("api.resend.com/*", json!({ "id": "re-1" }));

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .await
        .assert_redirect();

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        request.url() == "https://api.resend.com/emails"
            && request.has_header("Authorization", "Bearer re_env")
            && request.data()["from"] == "Env <env@example.com>"
    });

    Ok(())
}

#[laravel::test(app = resend_from_env)]
async fn stored_settings_win_over_env(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory()
        .sending_through(MailConfig::MailerSend { key: "mlsn.1".into() })
        .create()
        .await?;
    let http = client::fake();

    app.post("/settings/mail/test")
        .acting_as(&admin)
        .await
        .assert_redirect();

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        request.url() == "https://api.mailersend.com/v1/email"
            && request.data()["from"] == json!({ "email": "status@example.com", "name": "Status" })
    });

    Ok(())
}

#[laravel::test]
async fn the_stored_sender_applies_to_queued_mail(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { email: "ada@example.com" }).await?;
    MailSettings::factory().create().await?;
    let mail = mail::fake();
    let is_stored_sender = |sender: &Sender| {
        sender
            .from
            .as_ref()
            .is_some_and(|sender| sender.email() == "status@example.com")
    };

    app.post("/forgot-password")
        .form([("email", "ada@example.com")])
        .await
        .assert_redirect();
    app.post("/settings/invitations")
        .acting_as(&admin)
        .json(json!({ "email": "new@example.com", "role": "viewer" }))
        .await
        .assert_redirect();

    mail.assert_queued_where::<ResetPassword>(|queued| is_stored_sender(&queued.mailable().sender));
    mail.assert_queued_where::<TeamInvitation>(|queued| is_stored_sender(&queued.mailable().sender));

    let email = mail::render(ResetPassword {
        sender: mail.queued::<ResetPassword>()[0].mailable().sender.clone(),
        name: "Ada".into(),
        url: "https://uppy.test/reset".into(),
    })?;
    assert_eq!(email.from().to_string(), "Status <status@example.com>");

    Ok(())
}

#[laravel::test]
async fn without_stored_settings_mail_keeps_the_env_sender(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "ada@example.com" }).await?;
    let mail = mail::fake();

    app.post("/forgot-password")
        .form([("email", "ada@example.com")])
        .await
        .assert_redirect();

    mail.assert_queued_where::<ResetPassword>(|queued| queued.mailable().sender == Sender::default());

    Ok(())
}

#[laravel::test]
async fn postmark_receives_the_email(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*", json!({ "MessageID": "pm-42" }));

    let sent = PostmarkTransport {
        token: "pm-token".into(),
    }
    .send(&email()?)
    .await?;

    assert_eq!(sent.id(), Some("pm-42"));
    http.assert_sent(|request| {
        let data = request.data();

        request.url() == "https://api.postmarkapp.com/email"
            && request.has_header("X-Postmark-Server-Token", "pm-token")
            && data["From"] == "Uppy <alerts@uppy.test>"
            && data["To"] == "to@uppy.test,Second <second@uppy.test>"
            && data["Cc"] == "cc@uppy.test"
            && data["Bcc"] == "bcc@uppy.test"
            && data["ReplyTo"] == "ops@uppy.test"
            && data["Subject"] == "API is down"
            && data["TextBody"] == "API is down"
            && data["HtmlBody"] == "<p>API is down</p>"
            && data["Headers"] == json!([{ "Name": "X-Uppy-Monitor", "Value": "api" }])
    });

    Ok(())
}

#[laravel::test]
async fn mailersend_receives_the_email(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*", client::response().status(202).header("X-Message-Id", "ms-42"));

    let sent = MailerSendTransport { key: "mlsn.key".into() }.send(&email()?).await?;

    assert_eq!(sent.id(), Some("ms-42"));
    http.assert_sent(|request| {
        let data = request.data();

        request.url() == "https://api.mailersend.com/v1/email"
            && request.has_header("Authorization", "Bearer mlsn.key")
            && data["from"] == json!({ "email": "alerts@uppy.test", "name": "Uppy" })
            && data["to"] == json!([{ "email": "to@uppy.test" }, { "email": "second@uppy.test", "name": "Second" }])
            && data["cc"] == json!([{ "email": "cc@uppy.test" }])
            && data["bcc"] == json!([{ "email": "bcc@uppy.test" }])
            && data["reply_to"] == json!({ "email": "ops@uppy.test" })
            && data["subject"] == "API is down"
            && data["text"] == "API is down"
            && data["html"] == "<p>API is down</p>"
            && data["headers"] == json!([{ "name": "X-Uppy-Monitor", "value": "api" }])
    });

    Ok(())
}

/// Only its larger plans take headers.
#[laravel::test]
async fn mailersend_gets_the_email_without_headers_when_it_refuses_them(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "*",
        client::sequence()
            .push(
                client::response()
                    .status(422)
                    .json(json!({ "message": "Headers need another plan." })),
            )
            .push(client::response().status(202).header("X-Message-Id", "ms-42")),
    );

    MailerSendTransport { key: "mlsn.key".into() }.send(&email()?).await?;

    http.assert_sent_count(2);
    http.assert_sent(|request| request.data().get("headers").is_none() && request.data()["subject"] == "API is down");

    Ok(())
}

#[laravel::test]
async fn mailgun_receives_the_email_in_its_region(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "*",
        json!({ "id": "<mg-42@mg.example.com>", "message": "Queued. Thank you." }),
    );
    let transport = |region| MailgunTransport {
        key: "key-1".into(),
        domain: "mg.example.com".into(),
        region,
    };

    let sent = transport(MailgunRegion::Eu).send(&email()?).await?;
    transport(MailgunRegion::Us).send(&email()?).await?;

    assert_eq!(sent.id(), Some("<mg-42@mg.example.com>"));
    http.assert_sent(|request| {
        let data = request.data();

        request.url() == "https://api.eu.mailgun.net/v3/mg.example.com/messages"
            // `api:key-1`, as HTTP basic authentication.
            && request.has_header("Authorization", "Basic YXBpOmtleS0x")
            && data["from"] == "Uppy <alerts@uppy.test>"
            && data["to"] == "to@uppy.test,Second <second@uppy.test>"
            && data["cc"] == "cc@uppy.test"
            && data["bcc"] == "bcc@uppy.test"
            && data["h:Reply-To"] == "ops@uppy.test"
            && data["subject"] == "API is down"
            && data["text"] == "API is down"
            && data["html"] == "<p>API is down</p>"
            && data["h:X-Uppy-Monitor"] == "api"
    });
    http.assert_sent(|request| request.url() == "https://api.mailgun.net/v3/mg.example.com/messages");

    Ok(())
}

#[laravel::test]
async fn resend_receives_the_email(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*", json!({ "id": "re-42" }));
    let email = email()?;

    let sent = ResendTransport::new(Resend::new("re_key")).send(&email).await?;

    assert_eq!(sent.id(), Some("re-42"));
    http.assert_sent(|request| {
        let data = request.data();

        request.url() == "https://api.resend.com/emails"
            && request.has_header("Authorization", "Bearer re_key")
            && request.has_header("Idempotency-Key", email.id())
            && data["from"] == "Uppy <alerts@uppy.test>"
            && data["to"] == json!(["to@uppy.test", "Second <second@uppy.test>"])
            && data["cc"] == json!(["cc@uppy.test"])
            && data["bcc"] == json!(["bcc@uppy.test"])
            && data["reply_to"] == json!(["ops@uppy.test"])
            && data["subject"] == "API is down"
            && data["text"] == "API is down"
            && data["html"] == "<p>API is down</p>"
            && data["headers"] == json!({ "X-Uppy-Monitor": "api" })
    });

    Ok(())
}

#[laravel::test]
async fn a_provider_rejection_carries_its_message(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "*",
        client::response().status(401).json(json!({ "message": "Forbidden" })),
    );
    let transport = MailgunTransport {
        key: "wrong".into(),
        domain: "mg.example.com".into(),
        region: MailgunRegion::Us,
    };

    let error = transport.send(&email()?).await.unwrap_err().to_string();

    assert_eq!(error, "Mailgun rejected the email with HTTP 401: Forbidden");

    Ok(())
}

fn email() -> laravel::Result<Email> {
    mail::render(
        Message::new()
            .from(("alerts@uppy.test", "Uppy"))
            .reply_to("ops@uppy.test")
            .to("to@uppy.test")
            .to(("second@uppy.test", "Second"))
            .cc("cc@uppy.test")
            .bcc("bcc@uppy.test")
            .subject("API is down")
            .text("API is down")
            .html("<p>API is down</p>")
            .header("X-Uppy-Monitor", "api"),
    )
}

#[laravel::test]
async fn the_stored_smtp_password_is_not_sent_to_another_server(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    MailSettings::factory()
        .sending_through(MailConfig::Smtp {
            host: "smtp.example.com".into(),
            port: 587,
            encryption: Encryption::StartTls,
            username: Some("uppy".into()),
            password: Some("secret".into()),
        })
        .create()
        .await?;
    let form = |overrides: serde_json::Value| {
        let mut form = json!({
            "provider": "smtp",
            "host": "smtp.example.com",
            "port": 587,
            "username": "uppy",
            "password": "",
            "from_address": "status@example.com",
            "from_name": "Status",
        });
        form.as_object_mut()
            .unwrap()
            .extend(overrides.as_object().unwrap().clone());

        form
    };

    for changed in [
        json!({ "host": "elsewhere.example.net" }),
        json!({ "port": 2525 }),
        json!({ "username": "someone-else" }),
    ] {
        app.put("/settings/mail")
            .acting_as(&admin)
            .json(form(changed))
            .await
            .assert_invalid(&["password"]);
    }

    app.put("/settings/mail")
        .acting_as(&admin)
        .json(form(
            json!({ "host": "elsewhere.example.net", "password": "typed-again" }),
        ))
        .await
        .assert_redirect();

    match &*MailSettings::current().await?.unwrap().config {
        MailConfig::Smtp { host, password, .. } => {
            assert_eq!(host, "elsewhere.example.net");
            assert_eq!(password.as_deref(), Some("typed-again"));
        }
        other => panic!("expected SMTP settings, found {other:?}"),
    }

    Ok(())
}
