{lib}: let
  inherit (lib.neo.grafana) prom loki pq pqInstant lq lqLegend instantLoki pos thresholds thresholdsGreenRed redAt panel stat timeseries bars bargauge logs upDown stateTimeline table text row queryVar hostVar dashboard;

  fsFilter = ''fstype!~"tmpfs|ramfs|devtmpfs|overlay|squashfs|nsfs|fuse.*|autofs|9p",mountpoint!~"/(nix/store|boot)"'';
  diskUsed = sel: "100 * (1 - node_filesystem_avail_bytes{${sel}} / node_filesystem_size_bytes{${sel}})";
  diskUsedPct = diskUsed fsFilter;
  # attempt="scan" (monitoring-agent/_alloy.nix) shown as its own result.
  signIns = by: ''sum by (${by}) (label_replace(increase(neo_auth_events_total{event="login"}[$__interval]), "result", "scan", "attempt", "scan"))'';
  uptimeThresholds = thresholds "red" {
    orange = 99;
    green = 99.9;
  };
  fixedColor = matcher: color: {
    inherit matcher;
    properties = [
      {
        id = "color";
        value = {
          mode = "fixed";
          fixedColor = color;
        };
      }
    ];
  };

  # Alert rules: query A → B (last value; summaries read $values.B) → C (threshold on B), one series per fault.
  rule = {
    folder ? "neo",
    group ? "neo",
    ...
  } @ args:
    lib.neo.grafana.alertRule (removeAttrs args ["folder" "group"])
    // {
      folderUID = folder;
      ruleGroup = group;
      orgID = 1;
    };

  alertRules =
    [
      (rule {
        uid = "neo-app-down";
        title = "App does not answer";
        # job=uptime only (not uptime-tls, which is for neo-cert-name). host = app machine
        # (app_host), not the checker. max by (app, host, target) folds local and central
        # probes into one instance so one outage is one notification.
        expr = ''max by (app, host, target) (label_replace(1 - probe_success{job="uptime"}, "host", "$1", "app_host", "(.+)"))'';
        for = "5m";
        severity = "critical";
        summary = "{{ with $labels.app }}{{ . }} on {{ $labels.host }} ({{ $labels.target }}){{ else }}{{ $labels.target }}{{ end }} has not answered for 5 minutes.";
      })
      (rule {
        uid = "neo-server-silent";
        title = "Server stopped reporting";
        # Expected hosts from agents/ (monitoring-expected-hosts); agents without that list: machines seen in the last day.
        expr = ''(group by (host) (label_replace(neo_monitoring_expected_host, "host", "$1", "expected_host", "(.+)")) or group by (host) (max_over_time(node_boot_time_seconds[1d]))) unless group by (host) (node_boot_time_seconds)'';
        for = "5m";
        severity = "critical";
        summary = "{{ $labels.host }} has sent no numbers for over 5 minutes: it is off, offline or its monitoring agent stopped. The alert stays until it reports again.";
      })
      (rule {
        uid = "neo-cert-expiry";
        title = "Certificate expires soon";
        # Days left below 10 (SWAG renews 30 days ahead).
        expr = "10 - (min by (app, target) (probe_ssl_earliest_cert_expiry) - time()) / 86400";
        for = "1h";
        summary = "The HTTPS certificate of {{ $labels.target }} expires in less than 10 days and was not renewed.";
      })
      (rule {
        uid = "neo-cert-name";
        title = "Certificate does not fit the address";
        # uptime-tls (verification off) up while uptime is down: only the certificate is wrong. Over 15m: a restart fails both scrapes seconds apart.
        expr = ''min_over_time(probe_success{job="uptime-tls"}[15m]) == 1 unless on (host, target) max_over_time(probe_success{job="uptime"}[15m]) == 1'';
        for = "15m";
        summary = "The HTTPS certificate of {{ $labels.target }} is not valid for that address (wrong name, expired or an incomplete chain). The app itself answers, checked from {{ $labels.probe_from }}.";
      })
      (rule {
        uid = "neo-disk-full";
        title = "Disk almost full";
        expr = diskUsedPct;
        above = 90;
        for = "15m";
        summary = "{{ $labels.mountpoint }} on {{ $labels.host }} is {{ printf \"%.0f\" $values.B.Value }}% full.";
      })
      (rule {
        uid = "neo-unit-failed";
        title = "Service failed";
        expr = ''node_systemd_unit_state{state="failed"} == 1'';
        for = "10m";
        summary = "{{ $labels.name }} on {{ $labels.host }} has failed.";
      })
      (rule {
        uid = "neo-unit-restarting";
        title = "Service keeps restarting";
        # A crash loop is mostly "activating", so "Service failed" misses it; NRestarts counts automatic restarts only.
        expr = "increase(node_systemd_service_restart_total[15m])";
        above = 3;
        for = "5m";
        summary = "{{ $labels.name }} on {{ $labels.host }} restarted {{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}many{{ end }} times in 15 minutes: it starts and crashes again.";
      })
      (rule {
        uid = "neo-failed-logins";
        title = "Many failed sign-ins";
        # attempt="scan" cannot succeed. Ends below 5: increase() reads 10 events as 9.3 or 10.3, which flapped.
        expr = ''sum by (host, provider) (increase(neo_auth_events_total{event="login",result="failure",attempt!="scan"}[15m]))'';
        above = 10;
        recover = 5;
        for = "0s";
        summary = "{{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}Many{{ end }} failed {{ $labels.provider }} sign-ins on {{ $labels.host }} in the last 15 minutes.";
      })
      (rule {
        uid = "neo-server-errors";
        title = "App answers with errors";
        expr = ''(sum by (host, service) (rate(neo_http_requests_total{status_class="5xx"}[10m])) / sum by (host, service) (rate(neo_http_requests_total[10m]))) and on (host, service) sum by (host, service) (rate(neo_http_requests_total{status_class="5xx"}[10m])) > 0.02'';
        above = 0.2;
        for = "10m";
        summary = "{{ with $values.B }}{{ humanizePercentage .Value }}{{ else }}Many{{ end }} of requests to {{ $labels.service }} on {{ $labels.host }} end in a server error.";
      })
      (rule {
        uid = "neo-log-errors";
        title = "Many errors in the log";
        # Journal priority err and worse of the whole server; `or on () vector(0)` keeps a series, else the rule flips NoData/Normal.
        datasource = "loki";
        expr = ''sum by (host) (count_over_time({job="journal", level=~"err|error|crit|alert|emerg"} [1h])) or on () vector(0)'';
        above = 500;
        for = "15m";
        summary = "{{ $labels.host }} wrote {{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}many{{ end }} error lines in the last hour. The Logs dashboard shows which units.";
      })
      (rule {
        uid = "neo-log-flood";
        title = "A service floods the log";
        # Per unit (the server total says nothing); 15 minutes, not an hour: the query reads every journal stream every minute.
        datasource = "loki";
        expr = ''sum by (host, unit) (count_over_time({job="journal"} !~ `"(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS) [^ "]+ HTTP/[0-9.]+" [0-9]{3} |"stream":"http".*"message":"Request"` [15m]))'';
        above = 6000;
        for = "15m";
        summary = "{{ $labels.unit }} on {{ $labels.host }} wrote {{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}very many{{ end }} log lines in 15 minutes: it fills the journal and hides real errors.";
      })
      (rule {
        uid = "neo-coredump";
        title = "A program crashed";
        # The program name comes from the "Process N (name) … dumped core" line; the unit label has one instance per dump.
        datasource = "loki";
        expr = ''sum by (host, program) (count_over_time({job="journal", unit=~"systemd-coredump.*"} |= "dumped core" | regexp "Process [0-9]+ [(](?P<program>[^)]+)[)]" [1h])) or on () vector(0)'';
        above = 0;
        for = "0s";
        summary = "{{ $labels.program }} on {{ $labels.host }} crashed and wrote a core dump ({{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}one or more{{ end }} in the last hour). `coredumpctl` on that server shows the dumps.";
      })
      (rule {
        uid = "neo-alert-delivery-failed";
        title = "Alerts do not reach anybody";
        expr = ''sum by (host, integration) (increase(grafana_alerting_notifications_failed_total[1h]))'';
        above = 0;
        for = "15m";
        severity = "critical";
        summary = "Grafana on {{ $labels.host }} could not deliver {{ with $values.B }}{{ printf \"%.0f\" .Value }}{{ else }}some{{ end }} alert notifications through {{ $labels.integration }} in the last hour. `docker logs grafana | grep 'Notify for alerts failed'` names the error.";
      })
    ]
    ++ iso.alertRules;

  # What the dashboard files (_dashboards/, _iso27001/) get as `g`.
  helpers = {
    inherit prom loki pq pqInstant lq lqLegend pos thresholds thresholdsGreenRed redAt panel stat timeseries bars bargauge logs upDown stateTimeline table row queryVar hostVar dashboard fsFilter rule text diskUsed diskUsedPct signIns instantLoki uptimeThresholds fixedColor;
  };
  iso = import ./_iso27001.nix {
    inherit lib;
    h = helpers;
  };
in {
  folders =
    {
      neo.title = "Neo";
    }
    // iso.folders;
  dashboards =
    lib.mapAttrs (_: dashboard: {
      folder = "neo";
      inherit dashboard;
    }) {
      overview = import ./_dashboards/overview.nix {g = helpers;};
      server = import ./_dashboards/server.nix {g = helpers;};
      logs = import ./_dashboards/logs.nix {g = helpers;};
      logins = import ./_dashboards/logins.nix {g = helpers;};
    }
    // iso.dashboards;
  inherit alertRules;
}
