{...}: {
  flake.modules.nixos.vikunja-option = {
    config,
    lib,
    ...
  }:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; {
      options.neo.services.vikunja = mkOption {
        type = types.submodule {
          options =
            {
              enabled = mkEnableOption "to-do lists and projects, like Todoist" {rank = 0;};
              port = mkOption {
                type = types.port;
                internal = true;
                default = 3456;
                description = "Internal port Vikunja listens on (binds 127.0.0.1; SWAG via host.docker.internal + DNAT)";
              };
              allowRegistration = mkOption {
                type = types.bool;
                default = false;
                rank = 20;
                description = "Allow anyone who can reach the site to create an account. The first account becomes the admin and can always be created, even when this is off.";
                ui = lib.neo.ui.mkUi {label = "Open sign-up";};
              };
            }
            // lib.neo.mkReverseProxyOptions {
              subdomain = "tasks";
              auth.publicPaths = [
                "^/health$"
                "^/api/v1/info$"
                "^/api/"
                "^/dav"
                "^/\\.well-known/caldav"
                "^/feeds"
              ];
            }
            // lib.neo.mkSystemdUnits ["vikunja"]
            // lib.neo.mkAppdata "${config.neo.core.volumes.appdata}/vikunja"
            // lib.neo.mkServiceMeta {
              ownLogin = "Vikunja accounts";
              category = "Utilities";
              license = {
                spdx = "AGPL-3.0";
                url = "https://github.com/go-vikunja/vikunja/blob/main/LICENSE";
              };
              icon = ./icon.svg;
              tagline = "To-do lists and projects, like Todoist";
              description = ''
                Keep to-do lists and projects for yourself or the family: due dates, repeating tasks, labels and priorities, as a list, board, timeline or table.
                Import from Todoist, Microsoft To Do, Trello or TickTick.
              '';
              notes = ''
                Installed from nixpkgs and run by the NixOS vikunja module, bound to 127.0.0.1; SWAG reaches it through host.docker.internal. SQLite and uploads live in appdata (<appdata>/vikunja).
                The web UI is behind tinyauth. Official apps, /api, CalDAV (/dav), well-known discovery, notification feeds and /health skip it and use Vikunja's own accounts or tokens.
              '';
              replaces = ["Todoist" "Microsoft To Do" "Trello"];
              privacy = ["tasks"];
              projectUrl = "https://vikunja.io";
              githubUrl = "https://github.com/go-vikunja/vikunja";
              releaseUrl = "https://github.com/go-vikunja/vikunja/releases";
            }
            // lib.neo.mkSkillOptions {};
        };
        default = {};
        description = "Vikunja task manager";
      };
    };
}
