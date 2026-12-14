//! Devices on the server for the `hostDevices` option widget.
use std::path::Path;

use rocket::get;
use rocket::serde::json::Json;
use serde::Serialize;

use crate::commands::web::host_devices::{self, HostDevice};

#[derive(Serialize)]
pub struct HostDevicesResponse {
    devices: Vec<HostDevice>,
}

#[get("/widget/host-devices")]
pub async fn list_host_devices() -> Json<HostDevicesResponse> {
    let devices = rocket::tokio::task::spawn_blocking(|| host_devices::list(Path::new("/")))
        .await
        .unwrap_or_default();
    Json(HostDevicesResponse { devices })
}
