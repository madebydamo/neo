use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::utils::backup::store_ssh::{self, Connect, Opens, StoreRoute};
use crate::utils::backup::Source;

/// The stores of `--from-store`, each with its way in, and the key that opens
/// the picked client.
pub(crate) struct Stores {
    pub routes: Vec<StoreRoute>,
    /// A key file of yours that opens the picked client.
    pub key: Option<PathBuf>,
    pub sizes: Vec<(String, u64)>,
}

impl Stores {
    pub fn size_of(&self, client: &str) -> Option<u64> {
        let picked = self
            .routes
            .iter()
            .find_map(|r| r.picked.as_ref().map(|p| p.client.as_str()));
        let wanted = picked.unwrap_or(client);
        self.sizes
            .iter()
            .find(|(c, _)| c == wanted)
            .map(|(_, s)| *s)
    }
}

/// Ask each login what its store holds, show it with your keys, and pick a
/// client and folder when `pick` (no config repo given): `client`, the only
/// one your keys open, or ask (`ask`).
pub(crate) fn open_stores(
    logins: &[String],
    key: Option<&Path>,
    client: Option<&str>,
    pick: bool,
    ask: bool,
) -> Result<Stores> {
    let extra: Vec<PathBuf> = key.map(Path::to_path_buf).into_iter().collect();
    let mine = store_ssh::my_keys(&extra);
    let mut routes = Vec::new();
    let mut listings = Vec::new();
    for login in logins {
        let listing = store_ssh::fetch(login, key)?;
        store_ssh::show(&listing, &mine);
        routes.push(StoreRoute::new(
            &listing,
            Connect::Jump {
                login: login.clone(),
            },
        )?);
        listings.push(listing);
    }
    let mut found_key = None;
    if pick && !listings.is_empty() {
        // The store that holds the client asked for, else the first.
        let i = client
            .and_then(|c| listings.iter().position(|l| l.client(c).is_some()))
            .unwrap_or(0);
        let picked = store_ssh::pick(&listings[i], &mine, client, ask)?;
        let report = listings[i]
            .client(&picked.client)
            .context("picked client vanished")?;
        match store_ssh::opens(report, &mine) {
            Opens::Yes(m) => {
                println!(
                    "→ {} from {}, with {}",
                    picked.client, listings[i].host, m.label
                );
                found_key = m.private;
            }
            o => println!(
                "! {}: {} — trying with the keys you gave",
                picked.client,
                store_ssh::explain(report, &o)
            ),
        }
        routes[i].picked = Some(picked);
    }
    let sizes = listings
        .iter()
        .flat_map(|l| &l.clients)
        .filter_map(|c| c.size_bytes.map(|s| (c.name.clone(), s)))
        .collect();
    Ok(Stores {
        routes,
        key: found_key,
        sizes,
    })
}

/// `ssh+store://<client>@<login>/<folder>`: the store's route with that
/// backup picked (asks the login for the store's address and host key).
/// None for any other form.
pub(crate) fn spec_route(spec: &str, key: Option<&Path>) -> Result<Option<StoreRoute>> {
    let Some((client, login, folder)) = store_ssh::parse_spec(spec)? else {
        return Ok(None);
    };
    let listing = store_ssh::fetch(&login, key)?;
    let report = listing
        .client(&client)
        .with_context(|| format!("the store on {login} holds no client {client}"))?;
    let mine = store_ssh::my_keys(&key.map(Path::to_path_buf).into_iter().collect::<Vec<_>>());
    println!(
        "  {}: {}",
        client,
        store_ssh::explain(report, &store_ssh::opens(report, &mine))
    );
    let mut route = StoreRoute::new(&listing, Connect::Jump { login })?;
    route.picked = Some(store_ssh::Picked {
        client,
        folder,
        format: report.format.clone(),
    });
    Ok(Some(route))
}

/// `--from-backup`: `ssh+store://…` ([`spec_route`]) or any form
/// [`Source::from_location`] takes.
pub(crate) fn backup_source(spec: &str, work: &Path, key: Option<&Path>) -> Result<Source> {
    match spec_route(spec, key)? {
        Some(route) => route.picked_source(work)?.context("no backup picked"),
        None => Source::from_location(spec),
    }
}
