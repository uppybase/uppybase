use laravel::prelude::*;

use crate::actions::shared_announcements::Preview;
use crate::http::handlers::shared_announcements::PagesForm;

#[laravel::input]
#[validate(authenticated)]
pub struct PreviewForm {
    #[validate]
    pages: PagesForm,
}

/// Which pages an announcement would go on now, and who would hear of it. Nothing is saved.
pub async fn store(Valid(form): Valid<PreviewForm>) -> laravel::Result<Json<Preview>> {
    Ok(Json(form.pages.pages().await?.preview().await?))
}
