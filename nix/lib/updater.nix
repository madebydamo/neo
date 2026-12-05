# Updater run history: <appdata>/updater/{docker,system}/<utc>-<pid>.{json,log}, last.json -> current run.
# last.json moves at the start of a run, so a crash cannot leave it on a previous success.
{lib, ...}: let
  inherit ((import ./activation/dir.nix {inherit lib;}).libExtensions.activate-dir.neo) mkEnsureDirs;
in {
  libExtensions.updater = {
    neo = {
      mkUpdaterPaths = appdata: rec {
        stateDir = "${appdata}/updater";
        dockerHistoryDir = "${stateDir}/docker";
        systemHistoryDir = "${stateDir}/system";
        dockerLast = "${dockerHistoryDir}/last.json";
        systemLast = "${systemHistoryDir}/last.json";
      };

      mkUpdaterHistoryDirs = config: dirs:
        mkEnsureDirs config (map (dirPath: {
            inherit dirPath;
            mode = "0775";
            user = "homeserver";
            group = "homeserver";
          })
          dirs);
    };
  };
}
