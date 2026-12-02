# Grafana Alloy configuration of the monitoring agent (not a module: imported
# by default.nix; import-tree skips `_` files). Backtick strings are raw.
{
  lib,
  hostName,
  lokiUrl,
  prometheusUrl,
  tokenSet,
  vhosts,
  uptimeTargets,
  swagLogsOn,
  # neo.monitoring.scrapeTargets: {service, scrape, container|address, port, network, path, scheme, interval, auth, …}
  appTargets ? [],
  # target → env var holding its scrape credential (default.nix sets it in containerEnv.alloy)
  scrapeEnv,
  # The Monitoring server runs here: also check the addresses of the other
  # machines' agents (their files in /etc/neo-agents, monitoring/default.nix).
  central ? false,
  # sshd here accepts keys only (no password, no keyboard-interactive): a
  # sign-in with a user name that does not exist cannot succeed.
  sshKeysOnly ? false,
}: let
  inherit (lib) concatMapStrings concatStringsSep optionalString;
  str = builtins.toJSON;
  # Target names end up in the job label: letters, digits and _ only.
  targetName = n: lib.strings.sanitizeDerivationName (builtins.replaceStrings ["://" "/" ":" "." "-"] ["_" "_" "_" "_" "_"] n);
  bearer = optionalString tokenSet ''
    bearer_token = sys.env("NEO_INGEST_TOKEN")
  '';

  # {{ if eq .vhost "a.example.com" }}a{{ else if … }}{{ else }}other{{ end }}
  serviceTemplate =
    if vhosts == []
    then "other"
    else
      concatStringsSep "{{ else }}" (map (v: ''{{ if eq .vhost "${v.host}" }}${v.service}'') vhosts)
      + "{{ else }}other"
      + concatMapStrings (_: "{{ end }}") vhosts;

  ident = s: builtins.replaceStrings ["-" "."] ["_" "_"] s;
  appComponent = t: "app_${ident t.service}_${ident t.scrape}";
  appLabels = t: ''
    rule {
      replacement  = ${str t.path}
      target_label = "__metrics_path__"
    }
    rule {
      replacement  = ${str t.scheme}
      target_label = "__scheme__"
    }
    rule {
      replacement  = ${str t.service}
      target_label = "service"
    }
    rule {
      replacement  = ${str t.scrape}
      target_label = "scrape"
    }
    rule {
      replacement  = ${str "app/${t.service}"}
      target_label = "job"
    }
  '';
  # Optional metric relabeling per endpoint (neo.monitoring.apps.*.metrics.*.relabel).
  # Every app endpoint goes through its relabel component: the standard
  # neo_app_job_* metrics carry a `job` label, which Prometheus renames to
  # exported_job (the scrape job owns `job`); it is moved back first.
  fwd = t: "prometheus.relabel.${appComponent t}.receiver";
  relabelRule = r: let
    labelOnly = r.action == "labeldrop" || r.action == "labelkeep";
  in ''
    rule {
      ${optionalString (!labelOnly) "source_labels = ${str r.sourceLabels}"}
      regex         = ${str r.regex}
      action        = ${str r.action}
      ${optionalString (r.targetLabel != null) "target_label = ${str r.targetLabel}"}
      ${optionalString (r.action == "replace") "replacement = ${str r.replacement}"}
    }
  '';
  relabelBlock = t: ''
    prometheus.relabel ${str (appComponent t)} {
      rule {
        source_labels = ["exported_job"]
        regex         = "(.+)"
        target_label  = "job"
        replacement   = "$1"
      }
      rule {
        regex  = "exported_job"
        action = "labeldrop"
      }
      ${concatMapStrings relabelRule (t.relabel or [])}
      forward_to = [prometheus.remote_write.neo.receiver]
    }
  '';
  # Credentials, headers and query parameters of prometheus.scrape.
  scrapeExtra = t:
    optionalString (t.auth == "bearer") ''
      bearer_token = sys.env(${str (scrapeEnv t)})
    ''
    + optionalString (t.auth == "basic") ''
      basic_auth {
        username = ${str t.username}
        password = sys.env(${str (scrapeEnv t)})
      }
    ''
    + optionalString (t.headers != {}) ''
      http_headers = { ${concatStringsSep ", " (lib.mapAttrsToList (k: v: "${str k} = [${str v}]") t.headers)} }
    ''
    + optionalString (t.params != {}) ''
      params = { ${concatStringsSep ", " (lib.mapAttrsToList (k: v: "${str k} = ${str v}") t.params)} }
    '';
  appScrape = t: let
    c = appComponent t;
  in
    if t.container != null
    then ''
      // ${t.service} / ${t.scrape}: container ${t.container}:${toString t.port}${t.path}
      discovery.relabel ${str c} {
        targets = discovery.docker.apps.targets
        rule {
          source_labels = ["__meta_docker_container_name"]
          regex         = ${str "/${t.container}"}
          action        = "keep"
        }
        rule {
          source_labels = ["__meta_docker_network_name"]
          regex         = ${str t.network}
          action        = "keep"
        }
        rule {
          source_labels = ["__meta_docker_network_ip"]
          replacement   = ${str "$1:${toString t.port}"}
          target_label  = "__address__"
        }
        rule {
          source_labels = ["__address__"]
          target_label  = "instance"
        }
        ${appLabels t}
      }

      prometheus.scrape ${str c} {
        targets         = discovery.relabel.${c}.output
        scrape_interval = ${str t.interval}
        forward_to      = [${fwd t}]
        ${scrapeExtra t}
      }
      ${relabelBlock t}
    ''
    else ''
      // ${t.service} / ${t.scrape}: ${t.address}${t.path}
      discovery.relabel ${str c} {
        targets = [{ "__address__" = ${str t.address} }]
        ${appLabels t}
      }

      prometheus.scrape ${str c} {
        targets         = discovery.relabel.${c}.output
        scrape_interval = ${str t.interval}
        forward_to      = [${fwd t}]
        ${scrapeExtra t}
      }
      ${relabelBlock t}
    '';

  okCodes = lib.range 200 208 ++ lib.range 300 308 ++ [401 403];
  httpModule = codes: {
    prober = "http";
    timeout = "10s";
    http = {
      preferred_ip_protocol = "ip4";
      ip_protocol_fallback = true;
      follow_redirects = false;
      valid_status_codes = codes;
    };
  };
  # An app that is not published to the Internet is checked at SWAG's own TLS
  # listener (default.nix, selfTargets): the app's host name has to travel in
  # the Host header and as SNI, which is a module setting, so each such app
  # gets its own module. SNI also makes the certificate check work.
  withHost = vhost: m:
    m
    // {
      http =
        m.http
        // {
          headers.Host = vhost;
          tls_config.server_name = vhost;
        };
    };
  # Certificate verification off, everything else as in the paired module:
  # what it still reaches, the normal check could only lose on the certificate.
  tlsBlind = m:
    m
    // {
      http = m.http // {tls_config = (m.http.tls_config or {}) // {insecure_skip_verify = true;};};
    };
  baseModule = t: t.module or "http_app";
  moduleOf = t:
    if t.vhost or null != null
    then "${baseModule t}_self_${targetName t.name}"
    else baseModule t;
  selfModules = lib.listToAttrs (map (t:
    lib.nameValuePair (moduleOf t) (withHost t.vhost (httpModule (
      if baseModule t == "http_health"
      then lib.range 200 208
      else okCodes
    ))))
  (lib.filter (t: t.vhost or null != null) uptimeTargets));
  blackboxConfig = builtins.toJSON {
    modules =
      {
        # The address of an app (/): a redirect (login page) or 401/403 counts as up.
        http_app = httpModule okCodes;
        # A health path the app answers itself (neo.monitoring.apps.*.uptimePath).
        http_health = httpModule (lib.range 200 208);
      }
      // selfModules
      # The same checks without certificate verification: the "Certificate
      # does not fit the address" rule compares them with the normal ones.
      // lib.mapAttrs' (name: m: lib.nameValuePair "${name}_tlsblind" (tlsBlind m)) {
        http_app = httpModule okCodes;
        http_health = httpModule (lib.range 200 208);
      };
  };
  # https targets whose certificate is checked (the public addresses: the
  # self-checks above verify the name through SNI already).
  tlsTargets = lib.filter (t: t.vhost or null == null && lib.hasPrefix "https://" t.address) uptimeTargets;
in ''
  // Generated by neo (monitoring-agent). Edits are overwritten.

  loki.write "neo" {
    endpoint {
      url = ${str lokiUrl}
      ${bearer}
      max_backoff_period  = "1m"
      max_backoff_retries = 40
    }
    external_labels = { host = ${str hostName} }
  }

  prometheus.remote_write "neo" {
    endpoint {
      url = ${str prometheusUrl}
      ${bearer}
    }
    external_labels = { host = ${str hostName} }
  }

  // ── System log ────────────────────────────────────────────────────────────

  loki.relabel "journal" {
    forward_to = []

    // dockerd's journald-driver copy (only a container that sets log-driver
    // = "journald"; neo defaults to "local"). docker-<c>.service has the lines.
    rule {
      source_labels = ["__journal_container_name"]
      regex         = ".+"
      action        = "drop"
    }
    rule {
      source_labels = ["__journal__systemd_unit"]
      target_label  = "unit"
    }
    // No unit (kernel, sessions): the syslog identifier.
    rule {
      source_labels = ["__journal__systemd_unit", "__journal_syslog_identifier"]
      separator     = ";"
      regex         = `^;(.+)$`
      target_label  = "unit"
    }
    // One value for all sign-in sessions (session-42.scope → session.scope).
    rule {
      source_labels = ["unit"]
      regex         = `session-[0-9]+\.scope`
      replacement   = "session.scope"
      target_label  = "unit"
    }
    rule {
      source_labels = ["__journal_priority_keyword"]
      target_label  = "level"
    }
  }

  loki.source.journal "journal" {
    path          = "/var/log/journal"
    max_age       = "12h"
    relabel_rules = loki.relabel.journal.rules
    labels        = { job = "journal" }
    forward_to    = [loki.process.journal.receiver]
  }

  loki.process "journal" {
    // Colour codes some apps print.
    stage.replace {
      expression = `(\x1b\[[0-9;]*m)`
      replace    = ""
    }

    // tinyauth audit stream (JSON while the agent runs).
    stage.match {
      selector = `{unit="docker-tinyauth.service"} |= "\"stream\":\"audit\""`
      stage.json {
        expressions = { event = "", result = "", username = "", provider = "", ip = "", reason = "" }
      }
      stage.labels {
        values = { event = "", result = "", provider = "" }
      }
      stage.structured_metadata {
        values = { username = "", ip = "", reason = "" }
      }
    }

    // sshd sign-ins.
    stage.match {
      selector = `{unit="sshd.service"} |~ "^Accepted "`
      stage.regex {
        expression = `^Accepted (?P<method>\S+) for (?P<username>\S+) from (?P<ip>\S+)`
      }
      stage.static_labels {
        values = { event = "login", result = "success", provider = "ssh" }
      }
      stage.structured_metadata {
        values = { username = "", ip = "", method = "" }
      }
    }
    stage.match {
      selector = `{unit="sshd.service"} |~ "^(Failed |Invalid user )"`
      stage.regex {
        expression = `^(?:Failed \S+ for (?:invalid user )?|Invalid user )(?P<username>\S+) from (?P<ip>\S+)`
      }
      stage.static_labels {
        values = { event = "login", result = "failure", provider = "ssh" }
      }
      stage.structured_metadata {
        values = { username = "", ip = "" }
      }
    }
    ${optionalString sshKeysOnly ''
    // A user name sshd does not know, on a keys-only sshd: an Internet
    // scanner trying common names (ubuntu, admin, …), which cannot succeed.
    // Still counted and shown, kept apart with attempt="scan" so "Many
    // failed sign-ins" leaves it out. Failures of existing users stay as they are.
    stage.match {
      selector = `{unit="sshd.service", result="failure"} |~ "^(Invalid user |Failed [^ ]+ for invalid user )"`
      stage.static_labels {
        values = { attempt = "scan" }
      }
    }
  ''}

    // sudo: "alice : TTY=pts/0 ; PWD=/ ; USER=root ; COMMAND=/bin/ls".
    stage.match {
      selector = `{job="journal"} |~ " ; COMMAND=" != "NOT in sudoers" != "command not allowed"`
      stage.regex {
        expression = `^\s*(?P<username>\S+) : .*?USER=(?P<target>\S+) ; COMMAND=(?P<command>.*)$`
      }
      stage.static_labels {
        values = { event = "privileged", result = "success", provider = "sudo" }
      }
      stage.structured_metadata {
        values = { username = "", target = "", command = "" }
      }
    }
    stage.match {
      selector = `{job="journal"} |~ "(NOT in sudoers|command not allowed|incorrect password attempts?) ; "`
      stage.regex {
        expression = `^\s*(?P<username>\S+) : (?P<reason>[^;]+) ;.*?(?:USER=(?P<target>\S+) ; COMMAND=(?P<command>.*))?$`
      }
      stage.static_labels {
        values = { event = "privileged", result = "failure", provider = "sudo" }
      }
      stage.structured_metadata {
        values = { username = "", target = "", command = "", reason = "" }
      }
    }

    stage.match {
      selector = `{event=~"login|privileged"}`
      stage.metrics {
        metric.counter {
          name        = "auth_events_total"
          prefix      = "neo_"
          description = "Sign-in attempts (tinyauth, sshd) and sudo commands."
          match_all   = true
          action      = "inc"
          max_idle_duration = "24h"
        }
      }
    }

    forward_to = [loki.write.neo.receiver]
  }

  ${optionalString swagLogsOn ''
    // ── Web requests (SWAG) ─────────────────────────────────────────────────

    local.file_match "swag" {
      path_targets = [{ "__path__" = "/var/log/swag/neo-access.log", job = "swag" }]
      sync_period  = "30s"
    }

    loki.source.file "swag" {
      targets       = local.file_match.swag.targets
      tail_from_end = true
      forward_to    = [loki.process.swag.receiver]
    }

    loki.process "swag" {
      stage.json {
        expressions = { time = "", vhost = "host", method = "", path = "uri", status = "", ip = "remote_addr", rt = "request_time", referer = "" }
      }
      stage.timestamp {
        source = "time"
        format = "RFC3339"
      }
      stage.template {
        source   = "service"
        template = `${serviceTemplate}`
      }
      stage.template {
        source   = "status_class"
        template = `{{ printf "%.1s" .status }}xx`
      }
      stage.labels {
        values = { service = "", status_class = "" }
      }
      stage.label_drop {
        values = ["filename"]
      }
      stage.structured_metadata {
        values = { vhost = "", method = "", path = "", status = "", ip = "", referer = "" }
      }
      stage.metrics {
        metric.counter {
          name        = "http_requests_total"
          prefix      = "neo_"
          description = "Web requests through SWAG."
          match_all   = true
          action      = "inc"
          max_idle_duration = "24h"
        }
      }
      // A WebSocket (101) logs how long it stayed open, not how long the
      // answer took, so it stays out of the answer times.
      stage.match {
        selector = `{job="swag", status_class!="1xx"}`
        stage.metrics {
          metric.histogram {
            name        = "http_request_duration_seconds"
            prefix      = "neo_"
            description = "Time SWAG took to answer (WebSockets excluded)."
            source      = "rt"
            buckets     = [0.01, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10, 30]
            max_idle_duration = "24h"
          }
        }
      }
      forward_to = [loki.write.neo.receiver]
    }
  ''}

  // ── Numbers ───────────────────────────────────────────────────────────────

  prometheus.exporter.unix "node" {
    procfs_path    = "/proc"
    sysfs_path     = "/sys"
    rootfs_path    = "/rootfs"
    udev_data_path = "/rootfs/run/udev/data"
    enable_collectors  = ["systemd", "textfile"]
    disable_collectors = ["mdadm", "ipvs", "btrfs", "infiniband", "xfs", "nfs", "nfsd", "fibrechannel", "tapestats", "bcache", "arp"]

    systemd {
      unit_include    = `.+\.(service|timer)`
      // node_systemd_service_restart_total: a crash-looping unit is
      // "activating" most of the time and "failed" only now and then.
      enable_restarts = true
    }
    textfile {
      directory = "/etc/neo-textfile"
    }
    filesystem {
      mount_points_exclude = `^/(dev|proc|run|sys|var/lib/docker/.+|nix/store)($|/)`
      fs_types_exclude     = `^(autofs|binfmt_misc|bpf|cgroup2?|configfs|debugfs|devpts|devtmpfs|fusectl|hugetlbfs|iso9660|mqueue|nsfs|overlay|proc|procfs|pstore|rpc_pipefs|securityfs|selinuxfs|squashfs|sysfs|tracefs|tmpfs|ramfs|9p)$`
    }
    netclass {
      ignored_devices = `^(veth.*|br-.*|docker.*|lo)$`
    }
    netdev {
      device_exclude = `^(veth.*)$`
    }
  }

  discovery.relabel "node" {
    targets = prometheus.exporter.unix.node.targets
    rule {
      replacement  = "node"
      target_label = "job"
    }
  }

  prometheus.scrape "node" {
    targets         = discovery.relabel.node.output
    job_name        = "node"
    scrape_interval = "30s"
    forward_to      = [prometheus.remote_write.neo.receiver]
  }

  prometheus.exporter.cadvisor "containers" {
    docker_host      = "unix:///var/run/docker.sock"
    docker_only      = true
    storage_duration = "2m"
  }

  discovery.relabel "containers" {
    targets = prometheus.exporter.cadvisor.containers.targets
    rule {
      replacement  = "containers"
      target_label = "job"
    }
  }

  prometheus.scrape "containers" {
    targets         = discovery.relabel.containers.output
    job_name        = "containers"
    scrape_interval = "30s"
    forward_to      = [prometheus.relabel.containers.receiver]
  }

  prometheus.relabel "containers" {
    rule {
      source_labels = ["__name__"]
      regex         = "container_(cpu_usage_seconds_total|memory_working_set_bytes|network_receive_bytes_total|network_transmit_bytes_total|last_seen|start_time_seconds|spec_memory_limit_bytes)"
      action        = "keep"
    }
    rule {
      regex  = "id"
      action = "labeldrop"
    }
    forward_to = [prometheus.remote_write.neo.receiver]
  }

  // Counters derived from logs (sign-ins, web requests) live in Alloy's own registry.
  prometheus.exporter.self "alloy" { }

  prometheus.scrape "alloy" {
    targets         = prometheus.exporter.self.alloy.targets
    job_name        = "alloy"
    honor_labels    = true
    scrape_interval = "30s"
    forward_to      = [prometheus.relabel.alloy.receiver]
  }

  prometheus.relabel "alloy" {
    rule {
      source_labels = ["__name__"]
      regex         = "neo_.+|alloy_build_info|loki_write_(sent|dropped)_entries_total|prometheus_remote_storage_samples_(total|failed_total|dropped_total)"
      action        = "keep"
    }
    // loki_write_* name the Loki endpoint in "host"; keep it as "endpoint"
    // and let remote_write add this server's host label.
    rule {
      source_labels = ["__name__", "host"]
      regex         = "loki_write_.+;(.+)"
      target_label  = "endpoint"
    }
    rule {
      source_labels = ["__name__"]
      regex         = "loki_write_.+"
      target_label  = "host"
      replacement   = ""
    }
    rule {
      regex  = "component_id|component_path|filename"
      action = "labeldrop"
    }
    forward_to = [prometheus.remote_write.neo.receiver]
  }

  ${optionalString (uptimeTargets != []) ''
    // ── Uptime checks ───────────────────────────────────────────────────────

    prometheus.exporter.blackbox "uptime" {
      config = ${str blackboxConfig}
      ${concatMapStrings (t: ''
        target {
          name    = ${str (targetName t.name)}
          address = ${str t.address}
          module  = ${str (moduleOf t)}
          labels  = { app = ${str t.name}, app_host = ${str hostName}, probe_from = ${str hostName}${optionalString (t.vhost or null != null) ", target_url = ${str t.url}"} }
        }
      '')
      uptimeTargets}
    }

    discovery.relabel "uptime" {
      targets = prometheus.exporter.blackbox.uptime.targets
      rule {
        source_labels = ["__param_target"]
        target_label  = "target"
      }
      // An app checked at SWAG's TLS listener keeps its own address in the
      // series, not 127.0.0.1 (the alerts and the dashboard show it).
      rule {
        source_labels = ["target_url"]
        regex         = "(.+)"
        target_label  = "target"
      }
      rule {
        regex  = "target_url"
        action = "labeldrop"
      }
      rule {
        replacement  = "uptime"
        target_label = "job"
      }
    }

    prometheus.scrape "uptime" {
      targets         = discovery.relabel.uptime.output
      job_name        = "uptime"
      scrape_interval = "30s"
      scrape_timeout  = "15s"
      forward_to      = [prometheus.remote_write.neo.receiver]
    }
  ''}

  ${optionalString (tlsTargets != []) ''
    // ── Certificate check ───────────────────────────────────────────────────
    // The same addresses once more, with certificate verification off. When
    // this check works and the normal one does not, the server answers and
    // only its certificate is wrong (expired, wrong name, broken chain):
    // "Certificate does not fit the address" in monitoring/_grafana.nix.
    // Every five minutes: a certificate does not change in a minute.

    prometheus.exporter.blackbox "tlscheck" {
      config = ${str blackboxConfig}
      ${concatMapStrings (t: ''
        target {
          name    = ${str "${targetName t.name}_tlsblind"}
          address = ${str t.address}
          module  = ${str "${baseModule t}_tlsblind"}
          labels  = { app = ${str t.name}, app_host = ${str hostName}, probe_from = ${str hostName} }
        }
      '')
      tlsTargets}
    }

    discovery.relabel "tlscheck" {
      targets = prometheus.exporter.blackbox.tlscheck.targets
      rule {
        source_labels = ["__param_target"]
        target_label  = "target"
      }
      rule {
        replacement  = "uptime-tls"
        target_label = "job"
      }
    }

    prometheus.scrape "tlscheck" {
      targets         = discovery.relabel.tlscheck.output
      job_name        = "uptime-tls"
      scrape_interval = "5m"
      scrape_timeout  = "15s"
      forward_to      = [prometheus.relabel.tlscheck.receiver]
    }

    // Only whether the check worked: the other probe_* series of these
    // targets would double every uptime panel.
    prometheus.relabel "tlscheck" {
      rule {
        source_labels = ["__name__"]
        regex         = "probe_success"
        action        = "keep"
      }
      forward_to = [prometheus.remote_write.neo.receiver]
    }
  ''}

  ${optionalString central ''
    // ── Uptime checks of the other machines' apps ──────────────────────────
    // Each agent sends its checked addresses (agents/<source>.json, file_sd
    // format). Checked from here as well, so the apps of a machine that is
    // down still alert. Only http(s) addresses and Neo's own modules.

    discovery.file "agents" {
      files            = ["/etc/neo-agents/*.json"]
      refresh_interval = "1m"
    }

    discovery.relabel "agents" {
      targets = discovery.file.agents.targets
      rule {
        source_labels = ["__address__"]
        target_label  = "address"
      }
      rule {
        source_labels = ["address"]
        regex         = "https?://.+"
        action        = "keep"
      }
      rule {
        source_labels = ["module"]
        regex         = "http_app|http_health"
        action        = "keep"
      }
      rule {
        source_labels = ["app_host"]
        regex         = ".+"
        action        = "keep"
      }
      // This machine checks its own apps already.
      rule {
        source_labels = ["app_host"]
        regex         = ${str (lib.escapeRegex hostName)}
        action        = "drop"
      }
      rule {
        replacement  = ${str hostName}
        target_label = "probe_from"
      }
    }

    prometheus.exporter.blackbox "central" {
      config  = ${str blackboxConfig}
      targets = discovery.relabel.agents.output
    }

    discovery.relabel "central" {
      targets = prometheus.exporter.blackbox.central.targets
      rule {
        source_labels = ["__param_target"]
        target_label  = "target"
      }
      rule {
        replacement  = "uptime"
        target_label = "job"
      }
    }

    prometheus.scrape "central" {
      targets         = discovery.relabel.central.output
      job_name        = "uptime-central"
      scrape_interval = "30s"
      scrape_timeout  = "15s"
      forward_to      = [prometheus.remote_write.neo.receiver]
    }
  ''}

  ${optionalString (appTargets != []) ''
    // ── App metrics (neo.monitoring.apps) ───────────────────────────────────

    ${optionalString (builtins.any (t: t.container != null) appTargets) ''
      // Every network of a container, not only its first: gluetun (vpn)
      // serves the apps routed through it on their own networks.
      discovery.docker "apps" {
        host                = "unix:///var/run/docker.sock"
        refresh_interval    = "30s"
        match_first_network = false
      }
    ''}
    ${concatMapStrings appScrape appTargets}
  ''}
''
