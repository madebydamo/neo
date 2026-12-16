# Access control and inherited defaults

Two parts that share one mechanism:

1. **Inherited defaults.** A setting can take its default from another setting
   (server name, domain, default access). The web UI shows it the same way
   everywhere.
2. **Access control.** A default access for all apps (where they open from,
   login page, sign-in with the login page account) that every app follows
   until it is changed for that app, and an **Access** page (Settings → Access &
   backup → Access) that shows and edits every way into the server.

## Part 1 — Inherited defaults

### Rule

| The default is … | Declare it with | UI |
|---|---|---|
| another setting, or computed from it | `lib.neo.mkInheritedOption { from = "core.hostname"; default = …; }` | the value, chip **from Server name** (links to the source), **Use Server name** once changed |
| decided later, or "off" when empty | `nullOr` + `ui.emptyMeans = "Nix decides";` | the text as placeholder instead of "Not set" |
| a constant | plain `mkOption` | the value |

- `default` is the real value, so consumers read the option directly. No
  `nullOr` + null check in `default.nix`.
- A key in `settings.toml` overrides. Removing the key follows the source
  again. The form drops a value equal to the default, so "the same as the
  source" means "follow it".
- `from` is a settings path (`core.hostname`,
  `services.netbird-server.networkRange`, `access.defaultIngress`).
  `fromLabel` overrides the source's `ui.label`.
- `fromModule = true`: the option is declared where `config` is not
  available (inside `mkReverseProxyOptions`, `mkSsoOption`). A module gives it
  the source's value with `mkDefault` (`nix/modules/core/access.nix` does this
  for every service option marked so), and the extractor reads the source's
  value as the default.

### Pieces

| Piece | Where |
|---|---|
| Helper | `nix/lib/option.nix` (`mkInheritedOption`), `nix/lib/ui.nix` (`emptyMeans`) |
| Extractor | `extract_service_options.nix` (`inheritsMeta`: `inherits = { path; label; fromModule; }`) |
| Rust | `types/schema.rs` (`OptionInherits`, `OptionUi.empty_means`), `nix/sections.rs` (label, `url`) |
| Templates | `options/field_head` (chip, "changed here", "Use …"), `options/str`, `options/null_or` |
| Check | `inherited-defaults`: evaluates every service with a sentinel server name and domain. A visible default that contains them without `inherits` fails, and so does a description that says what empty falls back to ("Empty uses …") without `emptyMeans` or `inherits` |

Converted: git email, backup folder and store name, Tailscale / NetBird /
monitoring device names (from the server name); Gitea web and SSH addresses;
NetBird management URL and range; the CalDAV address of ical-sync; the Nix
build limits got `emptyMeans`.

## Part 2 — Access control

### Default access (`neo.access`, `nix/modules/core/access.nix`)

| Option | Default | Followed by |
|---|---|---|
| `defaultIngress` | all four places | each app's Reachable from (`mkReverseProxyOptions`) |
| `defaultLogin` | `true` | each app's Require login, if the app lets the user choose and does not fix it |
| `defaultSso` | `false` | each app's `sso` (`lib.neo.mkSsoOption`); needs tinyauth (assertion) |
| `defaultGeo` | empty lists (everyone) | each field of each app's `geo` (`mkReverseProxyOptions`), field by field |

An app that must not follow passes the value to `mkReverseProxyOptions`
(`ingress = ["local"]`, `auth.enabled = false`). Docmost keeps its own SSO
bridge (on by default), it is not an OIDC client.

### Geo & IP filter

`neo.access.defaultGeo` (rank 40, group **Geo & IP filter**) has five lists:
`countryWhitelist`, `countryBlacklist`, `continentBlacklist`, `ipWhitelist`,
`ipBlacklist`. Each app's `geo` (rank 107, its own collapsed **Geo & IP
filter** section in the service pane, `ui.groups.geo`) has the same five,
declared by `lib.neo.mkGeoFieldOptions` in both places. Each app field is a
`fromModule` inherited option of `access.defaultGeo.<field>`, so an app that
sets only Allowed countries still follows the default blocked countries and
IP rules. Until 2026-12 the lists were `services.swag.geo`, one set for the
whole server; migration `018-access-default-geo` moves them to
`[access.defaultGeo]`. An overlap of `ipWhitelist` and `ipBlacklist` is an
assertion, for the default and for each app whose IP lists differ from the
default (an app that follows the default does not repeat its message).

nginx (`nix/lib/reverseProxy/geo.nix`, written as `nginx/dbip.conf` in http
context):

1. The `geoip2` block reads `dbip-country-lite.mmdb` from the swag-dbip mod
   into `$geoip2_data_country_iso_code` and `$geoip2_data_continent_code`.
2. Policies: p0 is `defaultGeo`; every distinct other geo of a proxied app
   (`getProxiedServices`, the same set as the ingress maps) gets p1, p2, ….
   Lists are compared upper-cased, sorted and without repeats, so equal apps
   share one policy.
3. `map $host $neo_geo_policy { default p0; <host key> pN; }`, with the
   ingress host keys (`~*^<subdomain>(\.|$)` and the custom domains). Apps
   on p0 need no line.
4. `$geo-whitelist`, `$geo-blacklist` and `$continent-blacklist` are maps on
   `"$neo_geo_policy:<code>"`: `pN:CH yes` / `pN:RU no` are exact keys;
   a policy with Allowed countries adds `~^pN: no`, which exact keys beat.
   A policy without Allowed countries falls to `default yes`.
5. IP rules: one `geo $neo_ip_access_pN` per policy that has IP rules (nginx
   `geo` keeps longest-prefix match per policy), and
   `map $neo_geo_policy $neo_ip_access` picks the policy's variable.
6. `geo-access.conf` (server or location context): country and continent
   rules apply only to ingress class `web` (`$ingress_class` from
   `ingress-maps.conf`). Home network, Tailscale and NetBird visitors pass
   them, because db-ip has no country for private, CGNAT or ULA addresses
   and a CH-only app otherwise answered 404 to MagicDNS and Tailscale
   clients (Dec 2026). IP allow beats country, IP deny beats every class
   and the whitelist, `/_neo404/` is exempt. Whether Tailscale or NetBird may
   open the app at all is the app's ingress, checked before geo.

Hand-written vhosts, the root domain, Extra domain routes and the unknown-host
404 carry no app host key and use p0. A vhost built with
`mkSwagServer { geo = false; }` includes `geo-access.conf` only where it wants
it (NetBird server). Checks: `geo-policies` (the maps, `nginx -t` and real
requests with a stub for the geoip2 variables), `geo-access` (module
inheritance and the written `dbip.conf`).

`settings.toml`: `[access]` (a top-level table like `disko`, see
`util::TOP_SECTIONS`).

### SSO

`mkSsoOption` declares `sso` (rank 125, Access group). Inside `mkIf cfg.sso`
the app registers `neo.services.tinyauth.oidcClients.<id>` and reads the
client id, secret and issuer (example: `nix/services/vaultwarden`). Users are
then managed on the login page: its own users or an OAuth provider.

Done: Vaultwarden. Candidates (OIDC upstream, each needs a VM login test):
Immich, Mealie, Paperless, Karakeep, Gitea, Nextcloud (user_oidc), Vikunja,
Dawarich, Grafana (Monitoring), RustiCal, Beszel.

### Exposure (`neo.exposure`, `nix/modules/core/exposure.nix`)

- `neo.exposure.ports.<id> = { port; protocol; interface; label; service; login; open; }`
  — declared by the module that opens the port.
- `neo.exposure.report` (internal): apps (hosts, places, login page, SSO,
  `meta.ownLogin`, who may open them from tinyauth's ACLs), ports discovered
  from the firewall (global and per interface) and published Docker ports not
  bound to loopback, each matched to its description, SSH (keys, password
  login, console password, NetBird SSH) and the login page (users, providers,
  groups, OIDC apps).
- Each port carries `firewall`, what the host firewall does with it:
  `allowed` (a rule opens it to every network), `interface` (a rule for one
  network only), `docker` (no rule, but Docker publishes it: its forwarding
  rules come before the firewall, so every network reaches it), `blocked`, or
  `off` (firewall switched off). `address` is the Docker bind address.
- `mkServiceMeta { ownLogin = "Immich accounts"; }`: the app's own accounts. Computed
  from the app's settings in `option.nix` when it depends on them (Pi-hole
  password, registry users). Never set `meta` from `default.nix` under
  `mkIf cfg.enabled`: that recurses.
- Check `exposure-complete`: every open port, with every service on, has a
  description.

### Access page

`/configuration/access` (`routes/access.rs`, `templates/access.html.hbs`),
eval query `QueryKey::Access` (`extract_access.nix`).

The page first explains, then lets you change. The model it shows:
**where from** (Internet, home network, Tailscale, NetBird) → **door** (ports
through the firewall) → **guard** (login page, the app's own login, SSH keys,
nothing) → **inside** (apps, server shell, services).

1. Verdict (`routes/access_map.rs`): what is open, in words. Apps open to
   anyone on the internet, apps only behind their own login, apps with paths
   that skip the login page, ports that skip the firewall, unknown ports, SSH
   password login, firewall off; or "Nothing opens to the internet without a
   login". Each item filters the lists.
2. Access map (`access_map.rs`, lines by `static/access_map.js`): origins →
   doors (web, SSH, every other port group, with firewall chips and the guard)
   → behind the web door the apps grouped by exposure (`bucket_of`: open but
   should not be, public websites, the app's own login, behind the login page,
   home/VPN without login, home/VPN, nowhere). Only "open" is a problem: a
   login someone turned off, with no own login. An app whose module fixes the
   login off (`set by app`) and nobody changed it is a public website on
   purpose. Doors are one per service (web, SSH, then by `service`), with one
   firewall badge and one guard line; the details are in the tooltips.
   With rathole the server has no public address: the internet reaches only
   the web door, through the relay. A port Docker binds to one address is
   reached from the home network. Red moving lines are open entries. Hover
   shows a node's paths, a click pins them; a click on a group filters the
   apps list. On a phone the places are tabs (Internet first) and only what
   the chosen place reaches is listed.
3. Warnings left over: apps asking for login while tinyauth is off.
4. Default for all apps: four tiles, each with a small heading, the current
   value and one line of help. **Reachable from** (place buttons), **Login**
   and **Sign-in account** (a toggle; the whole tile is its label), and
   **Visitors by country and IP**: the summary ("All countries",
   "Only CH, DE", "Blocks RU, Asia · 2 IP rules") with an **Edit** button.
   The whole geo tile is one button and opens the geo dialog of the default.
5. Geo dialog (`templates/access_geo.html.hbs`, partials
   `partials/access_geo_*`, `access_geo.rs`, `static/access_geo.js`): one
   shared native `<dialog id="access-geo-dialog">` next to `#access-page`,
   not inside it, so no swap of the page (a toggle, an evaluation refresh)
   touches it. The page renders it only when the request does not target
   `#access-page` (`HX-Target`), so a page swap never brings a second one.
   The default tile and every app's geo chip (`data-neo-geo-open`) load that
   geo with `GET /access/geo?key=…` into the dialog and then `showModal`.
   Title "Geo & IP filter for <App>" (or "…: default for all apps"), a line
   saying what the lists follow (`GeoView.note`), the five lists as cards,
   and the current summary next to **Done**. Countries and IP ranges are
   chips with a remove button and a text field that takes several entries
   at once (commas or spaces); continents are seven toggle chips. An app's
   lists carry "changed" / "set by app" and **Use default**. Esc, the
   backdrop, × and Done close it, and the focus goes back to the chip or
   tile.

   Writes never re-render the dialog. Each one posts `path`, `op`
   (`add`, `remove`, `toggle`, `default`) and `value` to
   `POST /access/geo/set` from its card (`data-neo-geo-card`), so the
   server works on the list as it is now, not on a list the browser
   computed earlier. The answer is the card's list part only
   (`data-neo-geo-region`, swapped `outerHTML`) plus out-of-band its error
   line, the note, the summary and the opener chip or tile on the page.
   The text field and its form stay in place: the typed text is sent and
   the field cleared at once, so the cursor stays and the next entry can be
   typed while the first is saved. `hx-sync="closest dialog:queue all"`
   runs the writes one after another, in order. A refused entry comes back
   as the card's error; the script puts the text back into the field (before
   anything typed since) and marks it. When the control used is gone, the
   focus goes to the next chip of the list (else the last one, else the
   field), to the same continent chip, or after **Use default** to the
   field or the first continent. On close, after at least one write (once
   the queued ones are done), `#access-page` is fetched once more, so the
   counts, tags and the other apps that follow the default are right.
   A dialog, not an inline panel: the editor is too large for a table row,
   the page does not move, and the default and the apps work the same way.
6. Quick filters (`static/access_filter.js`): rows carry tags
   (`app_tags`, `access_ports::port_tags`, `bucket-<group>`); apps that do not
   match hide, ports dim. The choice survives re-renders (sessionStorage).
7. Apps: a row per app, places → geo chip → login page → account → who gets
   in; a place is red when the internet reaches the app without a login. The
   geo chip is a button (border, hover, focus ring, chevron) with the summary
   of what the app uses (its own lists, else the default); it opens the
   app's geo dialog. Badges "changed" / "set by app"; **Use defaults**
   removes the app's values, its geo lists included.
8. All ports in detail (closed; `access_ports.rs`): every port from its scope
   through the firewall, with its protection.
9. Logins: SSH keys (type, name, last characters), SSH access (`core.ssh.access`), password login, console
   password, NetBird SSH; login page users, providers, groups, OIDC apps.
   The links open the System pane (`/configuration/core/core?focus=…`).

Each click posts `path` + JSON `value` to `/access/set`, which builds a patch
for `apply_edit` (settings lock, secrets routing, like the form). Only the
three defaults, the five `access.defaultGeo.<field>` lists and an app's
`ingress` / `auth.enabled` / `sso` / `geo.<field>` are accepted. A value equal
to what the setting follows becomes an unset (an empty list for a default geo
list, the default's list for an app's). Geo lists also take `op`
(`/access/geo/set` shares `ops_for`): `add` adds the typed entries in `value`
to the list the field shows now (an app that followed the default keeps the
default's entries as its own), `remove` and `toggle` take one entry, and
`default` sets the list to what it follows, which unsets it. Geo entries are
checked before the write: country codes two letters (upper-cased),
continents AF, AN, AS, EU, NA, OC or SA, IP addresses and ranges as Nix
`ipRange` accepts them and also valid addresses with a prefix that fits, and
no range in both IP lists. Lists are stored sorted and without repeats. A
refused entry comes back under its field, not as a page error. The page
reads the
editable values from `settings.toml` and only the structure from the
evaluation, so it shows a click's result before the next evaluation.

## Later

- SSO for the candidate apps above.
- Per-app user access (tinyauth `access` / `groupAccess`) edited from the apps
  table.
- Other global defaults worth the same treatment: outgoing mail (SMTP) for every
  app that sends mail, an admin e-mail address, automatic image updates, a
  default for the AI assistant skills, a language / locale.
- Ingress for other non-HTTP ports (Syncthing) with per-interface firewall
  rules: out of scope for now. SSH has `core.ssh.access` (`nix/modules/core/ssh-guard.nix`),
  which locks SSH to NetBird and/or Tailscale with a watchdog (`neo-ssh-guard`)
  that reopens SSH publicly if every selected VPN client is down.
