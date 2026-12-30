use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    configure_committing().refresh_database()
}

/// The same application on a database that keeps what is written. Only there do two requests at the same moment each
/// have a transaction of their own, so a test has to bring its own database.
pub fn configure_committing() -> ApplicationBuilder {
    crate::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
        ("APP_ENV", "testing"),
        ("APP_DEBUG", "true"),
        ("BCRYPT_ROUNDS", "4"),
        ("BROADCAST_CONNECTION", "discard"),
        ("CACHE_STORE", "memory"),
        ("FEATURE_STORE", "memory"),
        ("INERTIA_SSR", "false"),
        ("MAIL_MAILER", "log"),
        ("MEASURE_CONNECTIONS", "false"),
        ("OTEL_SDK_DISABLED", "true"),
        ("PG_BIN_DIR", ""),
        ("QUEUE_CONNECTION", "sync"),
        ("SEARCH_ENGINE", "database"),
        ("SESSION_DRIVER", "memory"),
        ("SMS_SENDER", "log"),
        ("VERIFY_MONITOR_HOSTS", "false"),
        ("WORKFLOW_STORE", "memory"),
    ])
}
