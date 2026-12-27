{...}: {
  flake.modules.nixos.guide-location-timeline = {
    neo.guides.location-timeline = {
      title = "Your private location history";
      summary = "A map of where you have been, like Google Timeline, with your phone sending its location to your own server.";
      services = ["dawarich"];
      optional = ["tinyauth" "tailscale" "rathole"];
      privacy = ["location"];
      minutes = 20;
      tags = ["location" "privacy" "phone"];
      rank = 110;
      body = ./guide.md;
    };
  };
}
