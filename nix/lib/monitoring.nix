{lib, ...}: {
  libExtensions.monitoring.neo.monitoring = {
    # myapp_jobs_upload_failed_total → myapp_jobs_total{task="upload", status="failed"}
    nameToLabels = regex: labels: name:
      lib.imap1 (i: l: {
        inherit regex;
        targetLabel = l;
        replacement = "\$${toString i}";
      })
      labels
      ++ [
        {
          inherit regex;
          targetLabel = "__name__";
          replacement = name;
        }
      ];

    # OpenTelemetry exporters add otel_scope_* labels to every series and a
    # target_info series: noise for dashboards.
    dropOtelScope = [
      {
        action = "labeldrop";
        regex = "otel_scope_name|otel_scope_version|otel_scope_schema_url";
      }
      {
        action = "drop";
        regex = "target_info";
      }
    ];

    # hidePaths locations ("/metrics" exact, "^~ /prefix/") → 404, ahead of every other location.
    hidePathLocations = paths:
      lib.concatMapStrings (p: let
        match =
          if lib.hasPrefix "^~ " p
          then p
          else "= ${p}";
      in "  location ${match} { return 404; }\n")
      paths;
  };
}
