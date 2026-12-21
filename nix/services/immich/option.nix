{...}: {
  flake.modules.nixos.immich-option = {
    config,
    lib,
    ...
  }:
    with lib;
    with {inherit (lib.neo) mkOption mkEnableOption;}; {
      options.neo.services.immich = mkOption {
        type = types.submodule {
          options =
            {
              enabled = mkEnableOption "Your own Google Photos: back up, browse and share your photos and videos" {rank = 0;};
            }
            // lib.neo.mkReverseProxyOptions {
              subdomain = "immich";
              proxyTo = {
                app = "immich-server";
                port = 2283;
              };
              auth.publicPaths = [
                "^/share/"
                "^/.well-known/immich"
                "^/api/"
                "^/_app/immutable/"
              ];
            }
            // lib.neo.mkContainerDefinitions {
              "immich-server" = "ghcr.io/immich-app/immich-server:release";
              "immich-machine-learning" = "ghcr.io/immich-app/immich-machine-learning:release";
              "immich-redis" = "docker.io/valkey/valkey:9-alpine";
              # Immich 4 runs on PostgreSQL 19 with VectorChord 1.5 (its own compose pins
              # 19-vectorchord1.5.0). An existing 14 cluster is upgraded in place by starting
              # the same tag with -upgrade once; see the comment on mkPostgresSidecar.
              "immich-database" = "ghcr.io/immich-app/postgres:19-vectorchord1.5.0@sha256:a1c18549fff597b92a7b7dbe25aac3f0a284195b2ca49d89a5fb15a1a226e0c3";
            }
            // lib.neo.mkAppdata "${config.neo.core.volumes.appdata}/immich"
            // lib.neo.mkServiceMeta {
              ownLogin = "Immich accounts";
              category = "Media";
              license = {
                spdx = "AGPL-3.0";
                url = "https://github.com/immich-app/immich/blob/main/LICENSE";
              };
              icon = ./icon.svg;
              tagline = "Your own Google Photos";
              description = ''
                Your phones back up photos and videos automatically. Find pictures by face, place or anything you type, look back with memories and a map, and share albums with family.
                There are apps for Android and iPhone.
              '';
              notes = ''
                Face recognition and smart search run on this server with machine learning; nothing goes to a cloud service.
                Supports raw files and Live Photos.
              '';
              replaces = ["Google Photos" "iCloud Photos"];
              privacy = ["photos"];
              projectUrl = "https://immich.app/";
              githubUrl = "https://github.com/immich-app/immich";
              releaseUrl = "https://github.com/immich-app/immich/releases";
            }
            // lib.neo.mkSkillOptions {};
        };
        default = {};
        description = "Immich service configuration";
      };
    };
}
