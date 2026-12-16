use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use serde_json::json;
use toml_edit::DocumentMut;

use crate::commands::web::settings::toml_item_to_json;
use crate::utils::settings::item_at;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Country,
    Continent,
    Ip,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Kind::Country => "country",
            Kind::Continent => "continent",
            Kind::Ip => "ip",
        }
    }
}

pub(super) struct GeoField {
    pub id: &'static str,
    pub label: &'static str,
    help: &'static str,
    placeholder: &'static str,
    pub kind: Kind,
}

pub(super) const FIELDS: [GeoField; 5] = [
    GeoField {
        id: "countryWhitelist",
        label: "Allowed countries",
        help: "Only visitors from these countries get in. Empty allows all.",
        placeholder: "CH, DE",
        kind: Kind::Country,
    },
    GeoField {
        id: "countryBlacklist",
        label: "Blocked countries",
        help: "Visitors from these countries never get in.",
        placeholder: "RU, CN",
        kind: Kind::Country,
    },
    GeoField {
        id: "continentBlacklist",
        label: "Blocked continents",
        help: "Visitors from these continents never get in.",
        placeholder: "",
        kind: Kind::Continent,
    },
    GeoField {
        id: "ipWhitelist",
        label: "Always allow IPs",
        help: "Addresses or ranges that get in even from a blocked country.",
        placeholder: "203.0.113.0/24",
        kind: Kind::Ip,
    },
    GeoField {
        id: "ipBlacklist",
        label: "Always block IPs",
        help: "Addresses or ranges that never get in, not even from home.",
        placeholder: "198.51.100.7",
        kind: Kind::Ip,
    },
];

const CONTINENTS: [(&str, &str); 7] = [
    ("AF", "Africa"),
    ("AN", "Antarctica"),
    ("AS", "Asia"),
    ("EU", "Europe"),
    ("NA", "North America"),
    ("OC", "Oceania"),
    ("SA", "South America"),
];

pub(super) type Lists = [Vec<String>; 5];

pub(super) fn field_index(id: &str) -> Option<usize> {
    FIELDS.iter().position(|f| f.id == id)
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ReportGeoField {
    #[serde(default)]
    pub value: Vec<String>,
    #[serde(default)]
    pub from: Option<String>,
}

pub type ReportGeo = BTreeMap<String, ReportGeoField>;

pub(super) fn canonical(kind: Kind, list: &[String]) -> Vec<String> {
    let mut l: Vec<String> = list
        .iter()
        .map(|x| match kind {
            Kind::Ip => x.trim().to_string(),
            _ => x.trim().to_uppercase(),
        })
        .filter(|x| !x.is_empty())
        .collect();
    l.sort();
    l.dedup();
    l
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        && s.parse::<Ipv4Addr>().is_ok()
}

fn is_ipv6(s: &str) -> bool {
    let first_colon = match s.find(':') {
        Some(i) => i,
        None => return false,
    };
    s.bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        && !s[..first_colon].contains('.')
        && s.parse::<Ipv6Addr>().is_ok()
}

fn ip_ok(s: &str) -> bool {
    let (addr, prefix) = match s.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (s, None),
    };
    let max = if is_ipv4(addr) {
        32
    } else if is_ipv6(addr) {
        128
    } else {
        return false;
    };
    prefix.is_none_or(|p| {
        (1..=3).contains(&p.len())
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u32>().is_ok_and(|n| n <= max)
    })
}

pub(super) fn check(kind: Kind, raw: &str) -> Result<String, String> {
    let t = raw.trim();
    match kind {
        Kind::Country => {
            let c = t.to_uppercase();
            if c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()) {
                Ok(c)
            } else {
                Err(format!(
                    "\u{201c}{t}\u{201d} is not a two-letter country code (e.g. CH, DE)."
                ))
            }
        }
        Kind::Continent => {
            let c = t.to_uppercase();
            if CONTINENTS.iter().any(|(id, _)| *id == c) {
                Ok(c)
            } else {
                Err(format!(
                    "\u{201c}{t}\u{201d} is not a continent: use AF, AN, AS, EU, NA, OC or SA."
                ))
            }
        }
        Kind::Ip => {
            if ip_ok(t) {
                Ok(t.to_string())
            } else {
                Err(format!(
                    "\u{201c}{t}\u{201d} is not an IP address or range (e.g. 203.0.113.7 or 203.0.113.0/24)."
                ))
            }
        }
    }
}

pub(super) fn parse_entries(kind: Kind, text: &str) -> Result<Vec<String>, String> {
    let mut ok = Vec::new();
    let mut errs = Vec::new();
    for e in text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|e| !e.is_empty())
    {
        match check(kind, e) {
            Ok(v) => ok.push(v),
            Err(m) => errs.push(m),
        }
    }
    if !errs.is_empty() {
        return Err(errs.join(" "));
    }
    if ok.is_empty() {
        return Err("Type at least one entry.".into());
    }
    Ok(ok)
}

fn list_at(doc: &DocumentMut, base: &str, field: &str) -> Option<Vec<String>> {
    let path: Vec<&str> = base.split('.').chain([field]).collect();
    let v = toml_item_to_json(item_at(doc, &path)?)?;
    Some(
        v.as_array()?
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
    )
}

pub(super) fn set_at(doc: &DocumentMut, base: &str) -> [Option<Vec<String>>; 5] {
    std::array::from_fn(|i| list_at(doc, base, FIELDS[i].id).map(|l| canonical(FIELDS[i].kind, &l)))
}

pub(super) fn defaults_of(doc: &DocumentMut) -> Lists {
    set_at(doc, "access.defaultGeo").map(Option::unwrap_or_default)
}

pub(super) fn app_lists(geo: &ReportGeo, set: &[Option<Vec<String>>; 5], d: &Lists) -> Lists {
    std::array::from_fn(|i| {
        let f = geo.get(FIELDS[i].id);
        match (&set[i], f.and_then(|f| f.from.as_ref())) {
            (Some(l), _) => l.clone(),
            (None, Some(_)) => d[i].clone(),
            (None, None) => canonical(
                FIELDS[i].kind,
                &f.map(|f| f.value.clone()).unwrap_or_default(),
            ),
        }
    })
}

pub(super) fn fixed(geo: &ReportGeo, i: usize) -> bool {
    geo.get(FIELDS[i].id).is_none_or(|f| f.from.is_none())
}

fn continent_label(id: &str) -> &str {
    CONTINENTS
        .iter()
        .find(|(c, _)| *c == id)
        .map_or(id, |(_, l)| l)
}

fn short(list: &[String]) -> String {
    let shown = list.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if list.len() > 3 {
        format!("{shown} +{}", list.len() - 3)
    } else {
        shown
    }
}

pub(super) fn summary(l: &Lists) -> String {
    let mut parts = Vec::new();
    if !l[0].is_empty() {
        parts.push(format!("Only {}", short(&l[0])));
    }
    let blocked: Vec<String> = l[1]
        .iter()
        .cloned()
        .chain(l[2].iter().map(|c| continent_label(c).to_string()))
        .collect();
    if !blocked.is_empty() {
        parts.push(format!("Blocks {}", short(&blocked)));
    }
    if parts.is_empty() {
        parts.push("All countries".into());
    }
    let ips = l[3].len() + l[4].len();
    if ips > 0 {
        parts.push(format!("{ips} IP rule{}", if ips == 1 { "" } else { "s" }));
    }
    parts.join(" · ")
}

pub(super) fn restricts(l: &Lists) -> bool {
    l.iter().any(|x| !x.is_empty())
}

pub(super) fn ip_overlap(l: &Lists, i: usize, value: &[String]) -> Result<(), String> {
    let other = match FIELDS[i].id {
        "ipWhitelist" => 4,
        "ipBlacklist" => 3,
        _ => return Ok(()),
    };
    let both: Vec<&String> = value.iter().filter(|v| l[other].contains(v)).collect();
    if both.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} is already in {}. Remove it there first.",
            both.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            FIELDS[other].label
        ))
    }
}

#[derive(Serialize, Default)]
pub(super) struct GeoItem {
    text: String,
    value: String,
}

#[derive(Serialize, Default)]
pub(super) struct GeoChoice {
    id: &'static str,
    label: &'static str,
    on: bool,
    value: String,
}

#[derive(Serialize, Default)]
pub(super) struct GeoFieldView {
    id: &'static str,
    label: &'static str,
    help: &'static str,
    placeholder: &'static str,
    kind: &'static str,
    pub path: String,
    items: Vec<GeoItem>,
    choices: Vec<GeoChoice>,
    changed: bool,
    fixed: bool,
    reset: Option<String>,
    pub draft: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Default)]
pub(super) struct GeoView {
    key: String,
    pub summary: String,
    pub note: String,
    restricts: bool,
    pub changed: bool,
    fixed: bool,
    pub fields: Vec<GeoFieldView>,
}

pub(super) fn view(
    key: String,
    base: &str,
    lists: &Lists,
    set: &[Option<Vec<String>>; 5],
    follows: Option<&Lists>,
    is_fixed: impl Fn(usize) -> bool,
) -> GeoView {
    let fields: Vec<GeoFieldView> = FIELDS
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let list = &lists[i];
            let fixed = follows.is_some() && is_fixed(i);
            let changed = follows.is_some() && set[i].is_some();
            let without =
                |x: &str| json!(list.iter().filter(|y| *y != x).collect::<Vec<_>>()).to_string();
            GeoFieldView {
                id: f.id,
                label: f.label,
                help: f.help,
                placeholder: f.placeholder,
                kind: f.kind.id(),
                path: format!("{base}.{}", f.id),
                items: list
                    .iter()
                    .map(|x| GeoItem {
                        text: x.clone(),
                        value: without(x),
                    })
                    .collect(),
                choices: if f.kind == Kind::Continent {
                    CONTINENTS
                        .iter()
                        .map(|(id, label)| {
                            let on = list.iter().any(|x| x == id);
                            let mut next = list.clone();
                            if on {
                                next.retain(|x| x != id);
                            } else {
                                next.push(id.to_string());
                            }
                            GeoChoice {
                                id,
                                label,
                                on,
                                value: json!(canonical(Kind::Continent, &next)).to_string(),
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                changed,
                fixed,
                reset: match follows {
                    Some(d) if changed && !fixed => Some(json!(d[i]).to_string()),
                    _ => None,
                },
                draft: None,
                error: None,
            }
        })
        .collect();
    GeoView {
        key,
        note: note(&fields, follows),
        summary: summary(lists),
        restricts: restricts(lists),
        changed: fields.iter().any(|f| f.changed),
        fixed: fields.iter().any(|f| f.fixed && !f.changed),
        fields,
    }
}

fn note(fields: &[GeoFieldView], follows: Option<&Lists>) -> String {
    let Some(d) = follows else {
        return "Every app uses these lists until you change a list for that app.".into();
    };
    let mut parts = Vec::new();
    if fields.iter().any(|f| f.changed) {
        parts.push("Lists marked changed are set for this app only.");
    }
    if fields.iter().any(|f| f.fixed && !f.changed) {
        parts.push("Lists marked set by app are chosen by the app itself.");
    }
    if parts.is_empty() {
        return format!("This app follows the default for all apps: {}.", summary(d));
    }
    format!(
        "{} The others follow the default for all apps: {}.",
        parts.join(" "),
        summary(d)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(l: &[&str]) -> Vec<String> {
        l.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn entries_are_checked_like_the_nix_types() {
        assert_eq!(check(Kind::Country, " ch ").unwrap(), "CH");
        assert!(check(Kind::Country, "CHE").is_err());
        assert!(check(Kind::Country, "C1").is_err());
        assert_eq!(check(Kind::Continent, "as").unwrap(), "AS");
        assert!(check(Kind::Continent, "XX").is_err());
        for ok in [
            "203.0.113.7",
            "203.0.113.0/24",
            "2001:db8::/32",
            "::1",
            "::ffff:192.0.2.1",
        ] {
            assert!(check(Kind::Ip, ok).is_ok(), "{ok}");
        }
        for bad in [
            "203.0.113",
            "203.0.113.0/33",
            "999.1.1.1",
            "example.com",
            "1.2.3.4/",
            "2001:db8::/129",
            "1.2:3::",
        ] {
            assert!(check(Kind::Ip, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn typed_text_splits_and_reports_every_bad_entry() {
        assert_eq!(
            parse_entries(Kind::Country, "ch, de;at  fr").unwrap(),
            s(&["CH", "DE", "AT", "FR"])
        );
        let e = parse_entries(Kind::Country, "CH, Germany, X").unwrap_err();
        assert!(e.contains("Germany") && e.contains("\u{201c}X\u{201d}"));
        assert!(parse_entries(Kind::Ip, " , ").is_err());
    }

    #[test]
    fn summary_reads_as_one_line() {
        let none: Lists = Default::default();
        assert_eq!(summary(&none), "All countries");
        let l: Lists = [s(&["CH", "DE"]), vec![], vec![], vec![], vec![]];
        assert_eq!(summary(&l), "Only CH, DE");
        let l: Lists = [
            vec![],
            s(&["CN", "KP", "RU"]),
            s(&["AS"]),
            s(&["1.2.3.4"]),
            s(&["5.6.7.8"]),
        ];
        assert_eq!(summary(&l), "Blocks CN, KP, RU +1 · 2 IP rules");
        let l: Lists = [vec![], vec![], vec![], s(&["1.2.3.4"]), vec![]];
        assert_eq!(summary(&l), "All countries · 1 IP rule");
    }

    #[test]
    fn the_note_says_what_the_lists_follow() {
        let none: Lists = Default::default();
        let set: [Option<Vec<String>>; 5] = Default::default();
        let d = view(
            "default".into(),
            "access.defaultGeo",
            &none,
            &set,
            None,
            |_| false,
        );
        assert!(d.note.starts_with("Every app uses these lists"));
        let dflt: Lists = [vec![], s(&["RU"]), vec![], vec![], vec![]];
        let a = view(
            "app-x".into(),
            "services.x.geo",
            &dflt,
            &set,
            Some(&dflt),
            |_| false,
        );
        assert_eq!(
            a.note,
            "This app follows the default for all apps: Blocks RU."
        );
        let mut own = set.clone();
        own[0] = Some(s(&["CH"]));
        let l: Lists = [s(&["CH"]), s(&["RU"]), vec![], vec![], vec![]];
        let b = view(
            "app-x".into(),
            "services.x.geo",
            &l,
            &own,
            Some(&dflt),
            |i| i == 4,
        );
        assert!(b
            .note
            .starts_with("Lists marked changed are set for this app only."));
        assert!(b.note.ends_with("default for all apps: Blocks RU."));
        assert!(b
            .note
            .contains("chosen by the app itself. The others follow"));
    }

    #[test]
    fn overlap_names_the_other_list() {
        let l: Lists = [vec![], vec![], vec![], vec![], s(&["1.2.3.4"])];
        let e = ip_overlap(&l, 3, &s(&["1.2.3.4", "5.6.7.8"])).unwrap_err();
        assert!(e.contains("1.2.3.4") && e.contains("Always block IPs"));
        assert!(ip_overlap(&l, 4, &s(&["1.2.3.4"])).is_ok());
        assert!(ip_overlap(&l, 0, &s(&["CH"])).is_ok());
    }
}
