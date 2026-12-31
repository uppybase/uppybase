use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::{SecurityHeaders, TrustHosts};
use laravel::prelude::*;
use laravel::{Application, inertia, model};
use serde_json::json;

use crate::actions::configuration::Refusal;
use crate::actions::identity::KeyTaken;
use crate::actions::{alert_worker, engine};
use crate::config::proxies::Proxies;
use crate::http::middleware::{
    HandleInertiaRequests, encrypt_history, host_of, pass_on_after_a_move, read_job_output, serve_custom_domains,
    wait_out_a_copy,
};
use crate::models::User;
use crate::routes;
use crate::support::mailer::ConfigurableTransport;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, config| {
            let proxies = config.section::<Proxies>();

            if !proxies.list().is_empty() {
                middleware.trust_proxies(proxies.list());
            }

            // Custom domains take TrustHosts' place, right after SecurityHeaders, so rejections keep those headers.
            middleware
                .remove::<TrustHosts>()
                .remove::<SecurityHeaders>()
                .prepend(pass_on_after_a_move)
                // Before the framework reads the body, and for heartbeats that are passed on too.
                .prepend(read_job_output)
                .prepend(serve_custom_domains)
                // Before anything that reads a table, the list of custom domains included.
                .prepend(wait_out_a_copy)
                .prepend(SecurityHeaders);

            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
                web.append(encrypt_history);
            });
        })
        .with_errors(|errors, _| {
            // A rejected form is flashed to the session as old input; these would sit there in plain text.
            errors.dont_flash([
                "api_key",
                "s3_secret_access_key",
                "webhook_url",
                "url",
                "bot_token",
                "access_token",
                "routing_key",
                "user_key",
                "config_key",
                "signing_secret",
            ]);

            // The one that asked can go on with what has the key...
            errors.render(|error: &KeyTaken, _request, status| {
                let answer = json!({ "message": error.to_string(), "id": error.id });

                Some((status, Json(answer)).into_response())
            });

            errors.render(|error: &Refusal, _request, _status| Some(error.response()));

            // Clients go by the codes of these, also when the body never got as far as a handler...
            errors.respond(|response, _error, request| {
                let applies = ["/api/v1/apply", "/api/v1/apply/preview"].contains(&request.path());
                let refusal = Refusal::of_status(response.status()).filter(|_| applies);

                refusal.map_or(response, |refusal| refusal.response())
            });

            // A wrong method is refused before any route matches, so an API client would otherwise get an HTML page.
            // Custom status page domains keep their plain 404s, which say nothing about what the app serves...
            errors.respond(|response, _error, request| {
                let is_html = response
                    .headers()
                    .get("content-type")
                    .is_some_and(|value| value.as_bytes().starts_with(b"text/html"));
                let is_app_host = request
                    .host()
                    .eq_ignore_ascii_case(&host_of(&laravel::config().app.url));

                if !request.path().starts_with("/api/") || !is_html || !is_app_host {
                    return response;
                }

                let status = response.status();
                let message = status.canonical_reason().unwrap_or("Error");

                (status, Json(json!({ "message": message }))).into_response()
            });
        })
        .with_ticks(|ticks, _| {
            ticks
                .every(20.seconds(), engine::beat_worker)
                .name("worker-heartbeat")
                .immediately()
                .when(|host| host.is_worker() && !alert_worker::is_alert_worker(host));
            ticks
                .every(20.seconds(), engine::beat_alert_worker)
                .name("alert-worker-heartbeat")
                .immediately()
                .when(alert_worker::is_alert_worker);
            ticks
                .every(5.seconds(), alert_worker::run)
                .name("alert-worker")
                .immediately()
                .when(alert_worker::is_needed_by);
        })
        .with_services(|app| {
            // Every mailer MAIL_MAILER can name gives way to the mail settings stored in the app, when there are any.
            for driver in ["log", "smtp", "resend"] {
                app.mail().extend(driver, async |app, mailer| {
                    ConfigurableTransport::for_mailer(app.config(), &mailer)
                });
            }
        })
}

pub fn create() -> Application {
    configure().create()
}
