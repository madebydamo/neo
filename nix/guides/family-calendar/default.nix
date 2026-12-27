{...}: {
  flake.modules.nixos.guide-family-calendar = {
    neo.guides.family-calendar = {
      title = "A shared family calendar on every device";
      summary = "Keep the family's calendars and contacts at home, synced to every phone, tablet and computer, with school holidays added automatically.";
      services = ["rustical"];
      optional = ["calino" "ical-sync"];
      privacy = ["calendar" "contacts"];
      minutes = 20;
      tags = ["family" "calendar" "privacy"];
      rank = 50;
      body = ./guide.md;
    };
  };
}
