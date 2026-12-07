use laravel::testing::prelude::*;

#[laravel::test]
async fn the_api_reports_the_versions_of_uppybase_and_laravel(app: Application) {
    app.get("/api/version")
        .await
        .assert_ok()
        .assert_json(json!({ "uppybase": env!("CARGO_PKG_VERSION"), "laravel": laravel::VERSION }));
}
