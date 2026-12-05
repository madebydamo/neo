use std::sync::Arc;

use rocket::serde::json::Json;
use rocket::{get, State};

use crate::commands::web::resources::Snapshot;
use crate::commands::web::types::AppConfig;

/// The sampler throttles `/proc` reads independently of the request rate.
#[get("/resources/snapshot")]
pub async fn resources_snapshot(config: &State<Arc<AppConfig>>) -> Json<Snapshot> {
    Json(config.resources.snapshot().await)
}
