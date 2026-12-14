{...}: {
  flake.modules.nixos.homeassistant-monitoring = {
    config,
    lib,
    ...
  }: let
    cfg = config.neo.services.homeassistant;
    sel = lib.neo.grafana.appSelector "homeassistant";
    metricsPath = "/api/prometheus";
  in {
    config = lib.mkIf cfg.enabled {
      neo.monitoring.apps.homeassistant = {
        hidePaths = [metricsPath];
        metrics.hass =
          {path = metricsPath;}
          // (
            if cfg.discovery
            then {address = "127.0.0.1:${toString cfg.port}";}
            else {
              container = "homeassistant";
              inherit (cfg) port;
            }
          );

        alerts.battery-low = {
          title = "Battery low";
          expr = ''min by (host, entity, friendly_name) (homeassistant_sensor_battery_percent{${lib.neo.grafana.alertSelector "homeassistant"}})'';
          below = 15;
          recover = 25;
          for = "1h";
          severity = "info";
          summary = "The battery of {{ $labels.friendly_name }} is at {{ printf \"%.0f\" $values.B.Value }}% (Home Assistant on {{ $labels.host }}).";
        };

        dashboards.overview = {
          title = "Home Assistant";
          description = "Devices and sensors of Home Assistant: temperatures, humidity, power, batteries and devices that do not answer.";
          time = "now-24h";
          panels = with lib.neo.grafana;
            [
              (row "Home" null)
              (runningStat {
                service = "homeassistant";
                description = "The monitoring reads Home Assistant's metrics.";
              })
              (stat {
                title = "Devices and sensors";
                w = 4;
                h = 4;
                description = "Entities Home Assistant knows.";
                targets = [(pq "count(homeassistant_entity_available{${sel}})" "")];
                options.colorMode = "value";
                thresholds = thresholdsGreenRed [];
              })
              (stat {
                title = "Not answering";
                w = 4;
                h = 4;
                description = "Entities that are unavailable now, for example a device that is off or out of range.";
                targets = [(pq "count(homeassistant_entity_available{${sel}} == 0) or vector(0)" "")];
                thresholds = thresholds "green" {orange = 1;};
              })
              (stat {
                title = "Lowest battery";
                w = 4;
                h = 4;
                targets = [(pq "min(homeassistant_sensor_battery_percent{${sel}})" "")];
                unit = "percent";
                thresholds = thresholds "red" {
                  orange = 15;
                  green = 30;
                };
              })
              (stat {
                title = "Memory";
                w = 4;
                h = 4;
                targets = [(pq ''sum(container_memory_working_set_bytes{host=~"$host", name="homeassistant"})'' "")];
                unit = "bytes";
                options.colorMode = "value";
                thresholds = thresholdsGreenRed [];
              })
              (bars {
                title = "State changes";
                w = 24;
                h = 7;
                description = "How often a device or sensor changed its state: a light switched, a sensor reported.";
                targets = [(pq "sum(increase(homeassistant_state_change_total{${sel}}[$__interval]))" "changes")];
              })

              (row "Climate" null)
              (timeseries {
                title = "Temperature";
                targets = [(pq "homeassistant_sensor_temperature_celsius{${sel}}" "{{friendly_name}}")];
                unit = "celsius";
              })
              (timeseries {
                title = "Humidity";
                targets = [(pq "homeassistant_sensor_humidity_percent{${sel}}" "{{friendly_name}}")];
                unit = "percent";
              })
              (timeseries {
                title = "Heating target";
                description = "What the thermostats measure, and the temperature they aim for.";
                targets = [
                  (pq "homeassistant_climate_current_temperature_celsius{${sel}}" "{{friendly_name}}")
                  (pq "homeassistant_climate_target_temperature_celsius{${sel}}" "{{friendly_name}} target")
                ];
                unit = "celsius";
              })

              (row "Energy" null)
              (timeseries {
                title = "Power";
                description = "What the devices with a power meter (smart plugs, meters) use now.";
                targets = [(pq "homeassistant_sensor_power_w{${sel}}" "{{friendly_name}}")];
                unit = "watt";
              })
              (bargauge {
                title = "Energy used";
                description = "Energy counted by each meter in the selected time range.";
                targets = [(pq "sort_desc(increase(homeassistant_sensor_energy_kwh{${sel}}[$__range]) > 0)" "{{friendly_name}}")];
                unit = "kwatth";
                thresholds = thresholdsGreenRed [];
              })

              (row "Batteries and availability" null)
              (bargauge {
                title = "Batteries";
                targets = [(pq "sort(homeassistant_sensor_battery_percent{${sel}})" "{{friendly_name}}")];
                unit = "percent";
                thresholds = thresholds "red" {
                  orange = 15;
                  green = 30;
                };
              })
              (table {
                title = "Not answering now";
                description = "Unavailable entities. Check that the device is on, in range and has power.";
                targets = [(pqInstant "homeassistant_entity_available{${sel}} == 0" "")];
                transformations = [
                  {
                    id = "organize";
                    options.excludeByName = {
                      Time = true;
                      Value = true;
                      __name__ = true;
                      host = true;
                      instance = true;
                      job = true;
                      scrape = true;
                      service = true;
                    };
                  }
                ];
              })

              (row "Container" null)
            ]
            ++ containerPanels ''name="homeassistant"''
            ++ [
              (logs {
                title = "Errors and warnings";
                w = 24;
                h = 10;
                targets = [(lq ''{job="journal", host=~"$host", unit="docker-homeassistant.service"} |~ "(?i)(error|warn|exception|fail)"'')];
              })
            ];
        };
      };
    };
  };
}
