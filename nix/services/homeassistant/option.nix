{...}: {
  flake.modules.nixos.homeassistant-option = {
    config,
    lib,
    ...
  }:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; {
      options.neo.services.homeassistant = mkOption {
        type = types.submodule {
          options =
            {
              enabled = mkEnableOption "control lights, heating, plugs and sensors from one place, with automations that run at home" {rank = 0;};
              port = mkOption {
                type = types.port;
                internal = true;
                default = 8123;
                description = "Internal port Home Assistant listens on";
              };
            }
            // lib.neo.mkReverseProxyOptions {
              subdomain = "homeassistant";
              proxyTo.app = "homeassistant";
            }
            // lib.neo.mkContainerDefinitions {
              homeassistant = "lscr.io/linuxserver/homeassistant:latest";
            }
            // lib.neo.mkAppdata "${config.neo.core.volumes.appdata}/homeassistant"
            // lib.neo.mkServiceMeta {
              ownLogin = "Home Assistant accounts";
              category = "Utilities";
              license = {
                spdx = "Apache-2.0";
                url = "https://github.com/home-assistant/core/blob/dev/LICENSE.md";
              };
              icon = ./icon.svg;
              tagline = "Your own smart home hub";
              description = ''
                See and switch your lights, plugs, heating and sensors in one app, whatever brand they are.
                Automations such as "lights on at sunset" run on your server and keep working when the internet is down.
              '';
              notes = ''
                The homeserver login is in front. The first time you open the app, it asks you to create the owner account.
                The Home Assistant phone app cannot get past the homeserver login. To use it, turn off Require login for this app and rely on the Home Assistant account, ideally with two-factor sign-in turned on in your profile, or reach the app only over Tailscale or NetBird.
                Home Assistant runs in its own isolated network. Devices you add by address work. Devices that are only found automatically on the home network, or that need a USB stick, are not found.
                Neo adds the reverse proxy settings to the configuration file and otherwise leaves it to you. Clearing app data removes accounts, devices, automations and history.
              '';
              replaces = ["Google Home" "Amazon Alexa" "SmartThings"];
              privacy = ["smarthome" "automation"];
              projectUrl = "https://www.home-assistant.io";
              githubUrl = "https://github.com/home-assistant/core";
              releaseUrl = "https://github.com/home-assistant/core/releases";
            }
            // lib.neo.mkSkillOptions {};
        };
        default = {};
        description = "Home Assistant service configuration";
      };
    };
}
