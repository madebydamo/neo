use std::convert::Infallible;

use rocket::request::{FromRequest, Outcome, Request};

/// `HX-Request: true`, and the id in `HX-Target`.
pub struct Htmx(bool, Option<String>);

#[rocket::async_trait]
impl<'r> FromRequest<'r> for Htmx {
    type Error = Infallible;

    async fn from_request(req: &'r Request<'_>) -> Outcome<Self, Self::Error> {
        let is_htmx = req
            .headers()
            .get_one("HX-Request")
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let target = req.headers().get_one("HX-Target").map(str::to_string);
        Outcome::Success(Htmx(is_htmx, target))
    }
}

impl Htmx {
    pub fn is_htmx(&self) -> bool {
        self.0
    }

    pub fn target(&self) -> Option<&str> {
        self.1.as_deref()
    }
}
