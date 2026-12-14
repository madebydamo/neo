{...}: {
  flake.modules.nixos.guide-smart-home = {
    neo.guides.smart-home = {
      title = "Run your smart home at home";
      summary = "Lights, plugs, heating and sensors of any brand in one app, with automations that keep working when the internet is down.";
      services = ["homeassistant"];
      optional = ["tailscale" "netbird"];
      privacy = ["smarthome" "automation"];
      difficulty = "medium";
      minutes = 30;
      tags = ["smart home" "family" "privacy"];
      rank = 75;
      body = ./guide.md;
    };
  };
}
