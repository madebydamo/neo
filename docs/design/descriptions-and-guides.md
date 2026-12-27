# Descriptions, guides and the privacy map

Status: implemented · 2026-10-29 (proposed), updated 2026-11-17 to match the code

Neo's web UI is used by people who are not technical. Today the texts they see
are written for operators: upstream marketing, env var names, systemd syntax,
SWAG internals. This doc covers three things:

1. **Descriptions** – service and option texts that say what something does for you.
2. **Guides** – a knowledge base of nice setups ("ad blocking at home", "use your
   apps from anywhere with Tailscale"), with a *Do it with AI* button that lets
   the local Hermes walk you through it.
3. **Privacy map** – a picture of the data you spread over cloud services; click
   a tile (Calendar) to see the self-hosted alternative (RustiCal) and how to set
   it up.

All three are declared in Nix next to the services, so plugins can contribute,
links are checked at eval time, and Hermes gets the same content as the UI.

---

## 1. Service descriptions

### Problem

`mkServiceMeta.description` is used twice: as the 2-line card in the services
grid and as the pane header. The current texts mix three audiences:

- upstream pitch ("Changedetection.io is the best and simplest…", Hermes "$5 VPS")
- user value (often only in the first sentence, cut off on the card)
- operator notes: default credentials (mealie, dawarich), bypassed paths (dufs,
  rustical, calino, vikunja), pinned image tags (authentik, mealie, dawarich),
  internals (host.docker.internal, PROPFIND, AP_FRONTEND_URL)

### Proposal: split the meta fields

| Field | Shown in | Content |
|---|---|---|
| `tagline` | grid card, navigator tooltip, search | ≤ 80 chars. What you get. "Your own Google Photos" |
| `description` | pane header | 2–3 plain sentences: what you can do, what it replaces, who it is for |
| `notes` | collapsible "Good to know" in the pane | first login, which apps skip the login page, upgrade cautions, technical detail |
| `replaces` | search, privacy map | `[ "Google Photos" "iCloud Photos" ]` |
| `privacy` | privacy map | category ids, see §4: `[ "photos" ]` |

`tagline` falls back to the first sentence of `description` so plugins keep
working. `notes` is plain text (or a Markdown file path, rendered like guides).

### Writing rules

- Write for someone who knows what a calendar is, not what CalDAV is.
- Lead with the outcome ("Blocks ads on every device in your home"), not the
  technology ("DNS sinkhole").
- Name the familiar alternative when there is one ("like Google Photos").
- No superlatives, no upstream marketing, no version numbers.
- Operator facts go into `notes`, never into `tagline`/`description`.

Examples:

| Service | tagline | description |
|---|---|---|
| immich | Your own Google Photos | Phones back up photos and videos automatically. Find pictures by face, place or thing, and share albums with family. |
| pihole | Blocks ads for every device at home | Removes ads and trackers on phones, TVs and laptops without installing anything on them. Shows which devices talk to which sites. |
| rustical | Calendars and contacts that stay at home | Phones and computers sync with it like with Google or iCloud. Works with the built-in calendar apps on iPhone, Android, Mac and Windows. |
| tinyauth | The login page in front of your apps | Only you and the people you add can open your apps. Can sign in with Google or Microsoft. |
| docker-updater | Keeps your apps up to date | Checks for new app versions on a schedule and installs them. |

---

## 2. Option descriptions

### Findings (all 44 services, shared helpers, core)

No option lacks a description. The issues are quality and structure:

1. **Env var names lead the text** (14+ places): `AP_ENCRYPTION_KEY: …`,
   `PAPERLESS_SECRET_KEY: Django secret …`, `SECURITY_ENABLELOGIN`, `FIREFOX_CLI`.
2. **Internals in user text**: `services.swag.domain`, dnsmasq, OnSuccess hooks,
   Selkies, localPath/containerPath, "edge auth".
3. **Secrets read like plumbing**: database passwords and signing keys did not say
   what they protect or what changing them breaks. They stay visible (the
   operator sets each one, usually with Generate) — never hidden in Advanced.
4. **systemd calendar syntax** in backup, docker-updater, system-updater,
   ical-sync schedules.
5. **Almost no `ui.label`** outside tinyauth/swag/helpers: users see
   `enableSingleUserSystem`, `wireguardAddresses`, `garbageCollectOlderThan`.
6. **`enabled` texts are "X service"** (syncthing, searxng, pastebin "wantguns/bin").
7. **Missing `visibleWhen`**: `rebootAfterBoot` (on `activationMode=boot`),
   stirling `initialLogin*` (on `enableLogin`), authentik `email.*` (on `host`),
   gitea `ssh.*`, karakeep AI fields (on API key), hermes `llm.baseUrl`
   (provider = custom), tailscale `exitNodeAllowLanAccess` (on `exitNode`).
8. **Self-contradiction**: hermes `llm.model` says "leave empty" but defaults to
   a model; pihole `webPassword` says "Optional… do not leave it blank".

Worst offenders: `neo.iframeCookieSupport`, `hermes.superviseUpdates`,
`system-updater.rebootAfterBoot`/`activationMode`, `pihole.localIP`,
`tailscale.splitDns`, the whole `vpn` service (descriptions repeat the key).

The bar: tinyauth (groups, `visibleWhen`, `autoBan.ignoreIps` "Never ban"),
`registry.deleteEnabled`, `authentik.email.host` ("Empty: Authentik sends no
email"), `docmost.sso`.

### Rules (to add to AGENTS.md)

- First sentence: what the setting does for you, plain words, ≤ ~20 words.
- Optional second sentence: consequence or technical detail ("Changing it signs
  everyone out.").
- Say what empty / the default means.
- Env var names, file paths and unit names go in Nix comments, not descriptions.
- Every non-obvious key gets `ui.label`.
- Secrets stay visible; ports and plumbing go in `lib.neo.ui.groups.advanced`.

### Structural fixes

- **Schedule widget** (`ui.widget = "schedule"`): daily at / weekly on / every N
  hours, writes OnCalendar; raw expression stays available. Used by all four
  schedule options.
- **Choice where a free string is expected**: `vpn.vpnServiceProvider`,
  authentik `email.useTls`/`useSsl` → one "Encryption" choice,
  `core.timeZone` picker.

### Bug found during the audit

`nix/services/collabora/option.nix` declared `flake.modules.nixos.nextcloud-option`
(copied from nextcloud). Both definitions merge as deferred modules, so it
worked by accident; renamed to `collabora-option`.

---

## 3. Guides

### What a guide is

An outcome-focused page: *"Block ads for the whole home"*. It has a header
(services used, difficulty, time, which data it brings home), steps that link to
the exact settings, and checks ("open a news site on your phone — no ads").

### Declaration

Metadata in Nix, body in Markdown. Nix does not parse YAML front matter, and
keeping metadata in Nix lets eval validate it.

```nix
# nix/guides/adblock-at-home/default.nix   (auto-imported like services)
{...}: {
  flake.modules.nixos.guide-adblock-at-home = {
    neo.guides.adblock-at-home = {
      title = "Block ads for the whole home";
      summary = "Every phone, TV and laptop at home without ads, without installing anything on them.";
      icon = ./icon.svg;                # optional, like mkServiceMeta.icon
      services = [ "pihole" ];          # required services (enable button in the header)
      optional = [ "tailscale" ];       # services the guide mentions
      privacy = [ "browsing" ];         # §4 categories
      difficulty = "easy";              # easy | medium | advanced
      minutes = 15;
      tags = [ "network" "privacy" "family" ];
      rank = 20;                        # sort order on the guides page
      body = ./guide.md;
    };
  };
}
```

Guides live in `nix/guides/<id>/` (core) or anywhere in a plugin. `neo.guides`
is an `attrsOf` submodule (options in `nix/modules/core/guides.nix`), so plugins
add guides the same way they add services.

### Markdown and links

GitHub-style Markdown (CommonMark + tables), rendered by `pulldown-cmark` in the
CLI (`cli/src/commands/web/guides.rs`). Raw HTML is shown as text. Images next to the `.md` are copied to the store and served like
service icons.

Cross-links use a small URI scheme, so the author never writes a UI route:

| Link | Renders as |
|---|---|
| `[Pi-hole](service:pihole)` | service chip with icon and status dot → service pane |
| `[local IP](option:pihole.localIP)` | opens the pane scrolled to that field, highlighted; shows the current value |
| `[Tailscale guide](guide:private-traffic-tailscale)` | guide card link |
| `[Calendar](privacy:calendar)` | privacy map tile |

Inline helpers:

- `{{domain}}` and `{{service.pihole.url}}`: current values, so steps say
  `https://pihole.example.com` instead of `<sub>.<domain>`. Option values are
  not substituted; link the option with `option:` instead.
- Callouts: `> [!tip]`, `> [!warning]`, `> [!check]`. GitHub syntax, so the
  `.md` also reads fine on GitHub.

**Missing targets**: extract (`extract_guides.nix`) lists every `service:`,
`option:`, `guide:` and `privacy:` target that does not exist on this machine
as `brokenLinks`; the renderer shows those as plain text. A target can be
missing legitimately (a plugin service that is not installed), so this is not a
build error.

**Backlinks** are computed in extract, not written by hand:

- service pane → "Guides with Immich" (from `services` / `optional` and body links)
- guide → "Related guides" (shared services/tags + explicit `guide:` links both ways)
- privacy tile → guides tagged with that category

### Web UI

- **Guides** page in the navigator: card grid with search and filters (tag,
  difficulty, "uses only installed apps").
- **Guide page**: header (services with status, difficulty, time, data brought
  home, *Enable required apps* button, *Do it with AI* button), rendered body,
  related guides, "On this page" table of contents for long guides.
- **Service pane**: "Guides" strip under the description.
- Same Handlebars layout as the rest of the UI; progress/locks/htmx behave as
  everywhere else.

### Do it with AI

Each guide is also published as a Hermes skill `neo-guide-<id>` through the
existing collector (`nix/services/hermes/skills.nix`, `mkSkillMd`): the Markdown
body with links resolved to real URLs and option paths, plus a footer telling
Hermes how to run a guide:

1. Read current settings; skip steps that are already done.
2. Ask the user only what the guide cannot know (router model, phone OS).
3. Propose settings changes with `neo_settings_propose` (§3b); the user saves /
   applies from the card; wait for `neo_settings_status` = applied.
4. Run each `> [!check]` and report the result.
5. Never do destructive steps without explicit confirmation (as in the
   `neo-homeserver` skill).

Checks can carry a machine-readable command for Hermes:

````markdown
> [!check] Pi-hole answers DNS
> ```neo-check
> docker exec pihole dig +short doubleclick.net @127.0.0.1   # 0.0.0.0 = blocked
> ```
````

The UI shows the check as text; Hermes runs the command. The `neo-check` block
itself is shown only when Hermes is on.

*Do it with AI* opens the agent chat (§3a) with the guide skill loaded.

**Show guides** (`neo.services.neo.guides`, default on) hides the Guides tab,
the privacy map, the guides on service pages and the guide skills (the extracts
read `guidesEnabled` from `extract_lib.nix`).

---

## 3a. Agent chat in the neo web UI

A chat drawer inside the neo web UI, opened from:

- a guide: **Do it with AI** → session starts with `/neo-guide-<id>`
- a service pane: **Ask for help** → session starts with `/neo-<service>` plus
  context (service name, current settings with secrets redacted, unit health)
- the navigator: a general **Assistant** button

**Only shown when Hermes is enabled** (`neo.services.hermes.enabled`). With
Hermes off, these buttons, the per-guide AI hints and the drawer do not exist.
The guide page shows a single line "Enable the assistant to get step-by-step
help" linking to the Hermes pane.

### Transport: Hermes gateway API

Hermes' API server starts only with `API_SERVER_KEY` (≥16 characters): the
operator's **Gateway token** becomes that key, on `127.0.0.1:<gatewayPort>`
(`API_SERVER_HOST` / `API_SERVER_PORT`). neo-web gets the address and a key file
(`NEO_HERMES_URL`, `NEO_HERMES_TOKEN_FILE`); without them no AI button renders.

| neo-web route | Hermes |
|---|---|
| `POST /agent/open {context, fresh}` | `POST /api/sessions` (conflict = exists) + `GET /api/sessions/{id}/messages` |
| `POST /agent/chat {session_id, message, context, first}` (SSE) | `POST /api/sessions/{id}/chat/stream`, events passed through: `run.started`, `assistant.delta`, `tool.started/completed/failed`, `assistant.commentary`, `approval.request`, `assistant.completed`, `run.*`, `error`, `done` |
| `POST /agent/approve {run_id, choice}` | `POST /v1/runs/{run_id}/approval` (`once` / `session` / `always` / `deny`) |
| `POST /agent/stop {run_id}` | `POST /v1/runs/{run_id}/stop` |
| `POST /agent/render {text}` | — (guide renderer: Markdown + neo links) |

- **Auth**: neo web is behind tinyauth; the key is added server-side as
  `Authorization: Bearer` and never reaches the browser.
- **Session**: one per context, `neo-guide-<id>`, `neo-service-<name>`,
  `neo-general`; reopening resumes it, "New chat" adds a timestamp.
- **Context**: the first message of a chat carries `system_message` with the
  style rules (plain words, neo links, settings only via proposals), and for a
  service the redacted settings snapshot, for a guide the `neo-guide-<id>` skill.
- **Proposal cards**: tool events carry no results, so the drawer embeds the
  card for every `/proposals/<id>` link in a reply (the tool result tells Hermes
  to include it). After a card saves, an open settings pane of that service
  reloads (otherwise its next form Save would write the old values back).

### Who applies changes

Hermes **proposes**, the user **applies**. Settings changes go through the
settings tool (§3b): Hermes never edits `settings.toml` or runs `neo activate`
for a settings change. The proposal shows up in the chat as a card, and the
user's click runs the exact code path of the settings form and the Apply button.

For other actions (restart a unit, run a command), Hermes' own approval flow
is used: the event stream emits `approval.request`, the drawer renders a card
(what Hermes wants to do in plain words, the command) with **Approve** /
**Deny**, and the answer goes to `/v1/runs/{id}/approval`. Clarifying questions
(`/clarify`) render as buttons when Hermes offers choices.

Approval policy: restarts and anything destructive always ask; read-only
commands (status, logs, `neo-check`) do not.

---

## 3b. Settings tool

A small tool set neo exposes to Hermes so the agent can change settings by
option path, without touching files. It works from the chat drawer and also
from Telegram (where the card becomes a link to the proposal page).

### Tools (MCP)

neo web serves an MCP endpoint (`/internal/mcp`, JSON-RPC over HTTP); Hermes
gets it in `config.yaml` as `mcp_servers.neo = { url; headers.Authorization =
"Bearer ${NEO_AGENT_TOKEN}"; }` when the operator generates the **Settings tools
token** (the token itself only in `hermes.env` and a neo-web key file).

| Tool | Effect |
|---|---|
| `neo_settings_get(paths)` | current values + defaults + descriptions for option paths (`services.pihole.localIP`); secrets come back as `"<set>"` / `"<unset>"`, never the value, also inside entries (`accounts.tinyauth.password`; `web/redact.rs` walks the option type) |
| `neo_settings_schema(service)` | the option tree of one service (types, choices, labels), from the same extract the form uses; named-entry settings also list their `entries` and the entry `fields` (name, label, type, secret, generate) |
| `neo_settings_propose(summary, changes)` | create a proposal, **writes nothing**; returns `proposal_id` and a validation result |
| `neo_settings_status(proposal_id)` | `pending` / `saved` / `applied` / `rejected` / `stale`, plus activation result once applied |

`changes` is a list of operations on option paths:

```json
{
  "summary": "Turn on Pi-hole and use it for your home network",
  "changes": [
    { "op": "set",   "path": "services.pihole.enabled", "value": true },
    { "op": "set",   "path": "services.pihole.localIP", "value": "192.168.1.10" },
    { "op": "unset", "path": "services.pihole.upstream" },
    { "op": "generate", "path": "services.pihole.webPassword" },
    { "op": "set", "path": "services.x.accounts", "key": "tmr", "field": "username", "value": "tmr" },
    { "op": "ask", "path": "services.x.accounts", "key": "tmr", "field": "password", "group": "tmr-password" }
  ]
}
```

- `set` / `unset` (back to the default; with `key` the entry is removed) /
  `add` / `remove` (list items).
- `key` names one entry of an attrsOf option (created when missing), `field`
  a field inside it (dotted for nested submodules). Changing one entry never
  rewrites the whole map; a whole-entry `set` that would drop a set secret
  field is refused with a hint to set fields one by one.
- `generate` fills a secret with its own `helper` (e.g. `randomToken`, also a
  field's Generate button) at save time, so Hermes never sees or invents a
  secret value. A value at a secret position (top-level or nested) is refused.
- `copy` / `move` carry a value from another setting (`from: {path, key?,
  field?}`): a whole option, one entry or one field, secrets included. Renaming
  an entry is a `move` inside one option. The proposal stores only the two
  paths; neo reads the saved value (settings.toml with the secrets file laid
  over it, decrypting if needed) when the user saves, so the agent never sees
  it and the card shows `set`. A secret may only land on a secret position
  (`redact::secret_leak`), otherwise it could be read back with
  `neo_settings_get`. `REFUSED` applies to the source as well. Secrets the
  target had and the source lacks leave the secrets file.
- `ask` puts a password input on the card (show/hide, Generate in the
  browser); `ask` changes with the same `group` share one input. The value is
  sent with the Save / Save & apply click and goes straight into the patch: it
  is never stored in the proposal, logged or returned to the agent.

### Proposal

Stored by neo web in `$STATE_DIRECTORY/proposals.json` (written atomically,
no secret values: `ask` keeps the target path and input name, `generate` the
script path, `copy` / `move` the two setting paths), so a card survives the neo-web restart that Save & apply causes;
expires after a day. On `propose`, neo:

1. validates every path and value against the option schema (exists, type,
   enum/`ui.choices`, not `internal`) and rejects with a plain error the agent
   can fix;
2. records a fingerprint of the touched settings, so a later save detects that
   the user changed them meanwhile (`stale`, card offers "Recompute");
3. computes the semantic diff with the same code as the pending-changes view
   (`settings_semantic`), labels and descriptions resolved from the schema.

### Card in the chat

The chat drawer embeds `GET /proposals/<id>/card` (htmx, server-rendered) for
each proposal link in a reply; the same card is the page `/proposals/<id>`:

- the summary, then one row per change: an action badge (New / Set / Change /
  Remove / Reset), the **label** down to the entry and field (`Accounts › tmr ›
  Password`), old → new value of that entry or field (never the whole map),
  secrets as "set" / "not set" / "will be generated" / "you enter it below"
  (input field); a whole-map `set` lists the entries it adds and changes, and
  warns for each one it removes;
- validation state, and any other unsaved changes already pending (the user
  sees that Apply activates those too, as today);
- buttons: **Save & apply**, **Save** (pending, apply later from the action
  bar), **Edit in form** (opens the service pane with the change prefilled, not
  saved), **Reject**;
- lock-aware like every other button: `data-neo-lock="system:sh"` for Save and
  `system` for Save & apply (`lock_attr`), disabled while an activation runs.

After the click, the card turns into a status line (saved / activating… /
applied ✓ / failed with the log link) and the result is posted back into the
run, so Hermes can continue with the guide's next step and its checks.

### Same route as the UI

Today `/save/<service>` and `/save-core/<section>` each load the document,
replace a table, call `route_secrets` and `finish_save`. Those steps move into
one function, used by the form, the proposal and later a CLI command:

```rust
// cli/src/commands/web/settings/edit.rs
pub enum Edit {
    ReplaceService { service, table },        // the settings form
    ReplaceCore { section, payload },         // core sections
    Patch { ops: Vec<PathOp> },               // proposals (and `neo settings set`)
}
pub async fn apply_edit(config: &AppConfig, edit: Edit) -> Result<(), EditError>;
```

`apply_edit` always:

- takes `LockSpec::system_shared()` (`settings_lock`),
- loads the document, applies the edit,
- runs the plugin table cleanup when `core.plugins` changes,
- calls `route_secrets` with the touched scope (secrets go to `secrets.yaml` /
  `secrets.sops.yaml` exactly like a form save),
- calls `finish_save` (sorted write, rekey, background re-evaluation (`EvalPool::note_change`),
  action bar broadcast).

**Save & apply** then calls `apply_or_activate` (the `/changes/apply` handler),
so activation, its lock, the progress monitor and the action bar behave exactly
as with the Apply button. Proposals add no second write path and no direct
file access.

### Security

- The MCP endpoint is under `/internal/mcp` on neo web's loopback listener and
  requires the bearer token (404 without a token file). SWAG returns 404 for
  `/internal/` on the neo vhost.
- The agent's token can only create proposals and read redacted settings; save
  and apply need the logged-in user's click in the web UI (tinyauth session).
- Proposals cannot touch `core.secrets.*`, `core.plugins`, `disko`, SSH
  `authorizedKeys` or the neo/tinyauth `enabled` switch (refused with a hint to
  use the UI), so the agent cannot lock the user out.

### UI

- Drawer on the right (full screen on mobile), Handlebars partial + one JS
  module (`static/agent_chat.js`), with `agent_chat.test.js` under
  `just test-widgets`.
- Messages render Markdown with the same renderer and link scheme as guides,
  so `option:pihole.localIP` in a Hermes answer becomes a clickable field link.
- Tool activity collapsed by default ("Checked Pi-hole status ✓").
- The guide page highlights the step Hermes is on, if the run reports it
  (skill emits `step: <n>` markers; optional).

### Open

- Approval granularity per tool (Hermes decides which commands ask).
- Hermes has full host access (wheel, docker): proposals are the cooperative
  path, not a sandbox.

### First guides

| id | Guide | Services / options |
|---|---|---|
| `private-traffic-tailscale` | Keep your app traffic private with Tailscale (devices talk to the server directly; certificates still need port 80 or Rathole) | tailscale `splitDns`, `ingress`, rathole `certificateOnly` |
| `adblock-at-home` | Block ads for the whole home | pihole; router DNS setting |
| `leave-google-photos` | Leave Google Photos | immich (+ phone app backup) |
| `share-photo-albums` | Share photo albums with friends and family | immich shared albums / links (upload links for parties) |
| `family-calendar` | A shared family calendar on every device | rustical, calino, ical-sync (school/holiday feeds), DAVx5 / iOS |
| `family-passwords` | A password manager for the whole family | vaultwarden |
| `go-paperless` | Scan letters and find them again | paperless |
| `location-timeline` | Your private location history | dawarich + OwnTracks |
| `offsite-backup` | Back up to a friend's server | backup |
| `reach-from-internet` | Make your apps reachable without opening the router | rathole / streamproxy, `ingress` |
| `sign-up-with-approval` | Let family sign up, with your approval | authentik enrollment + tinyauth oauth, allowed group = approval |
| `private-search` | Private search as your browser default | searxng |
| `tv-without-sponsors` | YouTube on the TV without sponsor segments | isponsorblocktv |
| `office-together` | Edit office documents together | nextcloud + collabora |
| `apps-through-vpn` | Send your apps through a VPN | vpn (AirVPN) + `vpn.enabled` on firefox, webtop, searxng, karakeep, changedetection |

---

## 4. Privacy map

A page (and a dashboard teaser) showing the kinds of personal data people
usually hand to cloud companies, as a grid of tiles around a house.

Clicking a tile opens a panel:

- **What the cloud keeps**: "Google Calendar knows who you meet, when and where."
- **At home with**: the services tagged with that category (RustiCal, Calino,
  ical-sync), each with status (installed ✓ / Enable) and its tagline.
- **How to set it up**: the guides for that category, each with *Do it with AI*.

Tiles of categories already covered by enabled services are highlighted. That
gives a "how much of my data is at home" overview without any scoring.

### Categories

Declared in `nix/modules/core/privacy.nix` (extendable by plugins via
`neo.privacy.categories.<id>`), each with `label`, `icon`, `cloud` (what the big
providers keep), `home` (what changes at home), `examples` (Google Calendar,
iCloud…) and `rank`. The page (`/configuration/privacy`, Guides tab) draws the
"at home" categories inside a house and the rest under "Still in the cloud";
`#<id>` opens a category's panel (used by `privacy:` links). A teaser links to it
from the Services and Guides tabs.

| id | Label | Services today |
|---|---|---|
| `calendar` | Calendar | rustical, calino, ical-sync, nextcloud |
| `contacts` | Contacts | rustical, nextcloud |
| `photos` | Photos & videos | immich |
| `passwords` | Passwords | vaultwarden |
| `location` | Location history | dawarich |
| `documents` | Letters & documents | paperless, stirling-pdf, bentopdf, convertx, nextcloud |
| `files` | Files | nextcloud, syncthing, filebrowser, dufs, convertx |
| `notes` | Notes & wiki | docmost, nextcloud |
| `tasks` | To-dos | vikunja, rustical |
| `bookmarks` | Bookmarks & read-later | karakeep |
| `search` | Web search | searxng |
| `browsing` | Browsing & ads | pihole, vpn, firefox, webtop |
| `recipes` | Recipes & meal plans | mealie |
| `code` | Code & config | gitea |
| `automation` | Automations | activepieces, homeassistant |
| `smarthome` | Smart home | homeassistant |
| `assistant` | AI assistant | hermes |

Services opt in with `mkServiceMeta { privacy = [ "calendar" "contacts" ]; }`;
unknown ids are a build warning (not an error, so plugins never break a build).
Guides tag themselves with `privacy = [ … ]`. A category counts as "at home"
once a tagged service is enabled.

---

## Rollout

1. **Meta split**: add `tagline`, `notes`, `replaces`, `privacy` to
   `mkServiceMeta`, extract and templates; rewrite all 44 service texts. Fix the
   collabora module name.
2. **Option texts**: rewrite per the rules, add labels/groups/`visibleWhen`;
   style rule in AGENTS.md. Secret generation and the schedule widget as
   separate changes.
3. **Guides**: `mkGuide`, `neo.guides`, extract, link validation check,
   pulldown-cmark renderer, Guides page, service-pane strip; first 3 guides
   (`adblock-at-home`, `private-traffic-tailscale`, `family-calendar`).
4. **Settings tool**: `settings/edit.rs` (`apply_edit`, form routes moved onto
   it), proposals + card route, MCP endpoint, Hermes `mcp_servers` wiring.
5. **Agent chat**: `/agent/*` proxy, chat drawer with proposal and approval
   cards, *Ask for help* on service panes; guide → Hermes skill and *Do it with
   AI*, `neo-check` blocks.
6. **Privacy map**: categories, tagging, page and panel.
7. Remaining guides.

## Decisions

- **Applying changes**: Hermes proposes settings changes through the settings
  tool; the user saves / applies from a card in the chat, through the same
  `apply_edit` + `apply_or_activate` path as the form and the Apply button
  (§3b). AI features only exist when Hermes is enabled.
- **Translations**: English only for now. Keep the door open: `body` accepts a
  path today and may later accept `{ en = ./guide.md; de = ./guide.de.md; }`;
  `title`/`summary` likewise. Link targets and `{{…}}` placeholders are
  language-neutral, so translated files reuse them.
- **Public site**: not now. Keep the renderer free of web-UI state so a static
  export (`neo guides export <dir>`, live values replaced by examples) can be
  added later.
