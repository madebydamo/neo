use rocket::response::content::RawHtml;

use super::escape::escape_html;

#[derive(Clone, Copy, Debug)]
pub enum AlertKind {
    Success,
    Error,
    Info,
}

impl AlertKind {
    fn class(self) -> &'static str {
        match self {
            AlertKind::Success => "alert-success",
            AlertKind::Error => "alert-error",
            AlertKind::Info => "alert-info",
        }
    }
}

/// `msg` is escaped.
pub fn alert_html(kind: AlertKind, msg: &str) -> String {
    format!(
        r#"<div class="alert {} text-sm">{}</div>"#,
        kind.class(),
        escape_html(msg)
    )
}

/// A button row's status, escaped.
pub fn err_span(msg: &str) -> RawHtml<String> {
    RawHtml(format!(
        r#"<span class="text-error text-xs">{}</span>"#,
        escape_html(msg)
    ))
}

/// Fills a dialog body, escaped.
pub fn err_div(msg: &str) -> RawHtml<String> {
    RawHtml(format!(
        r#"<div class="text-error text-sm">{}</div>"#,
        escape_html(msg)
    ))
}
