use laravel::event::{Event, listener};
use laravel::model::{Created, Deleted, Updated};

use crate::models::StatusPage;

// Every write path, the API's included, changes which page a custom domain serves.
#[listener]
pub async fn forget_created_status_page_domains(_event: Event<Created<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}

#[listener]
pub async fn forget_updated_status_page_domains(_event: Event<Updated<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}

#[listener]
pub async fn forget_deleted_status_page_domains(_event: Event<Deleted<StatusPage>>) -> laravel::Result<()> {
    StatusPage::forget_custom_domains().await
}
