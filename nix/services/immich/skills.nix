{...}: {
  flake.modules.nixos.immich-skills = {
    config,
    lib,
    ...
  }: {
    config.neo.services.immich.skill.conf = lib.neo.mkServiceSkill {
      service = "immich";
      inherit config;
      description = "Immich photos, API keys, libraries";
      tags = ["neo" "immich" "photos"];
      body = ''
        ## When to Use
        Photo library, mobile backup, API keys, machine learning jobs, storage.

        ## Architecture notes
        - Related: immich-drop for public upload links

        ## Credentials
        - Users/API keys: created in Immich UI (Account → API Keys) — not in Neo settings
        - Edge: tinyauth; share/API publicPaths for clients

        ## Procedures
        1. Check all immich containers healthy
        2. API: `x-api-key` header with user-created key
        3. Storage growth: inspect media/appdata volumes

        ## Pitfalls
        - Clearing appdata destroys library metadata; media may be separate
        - Heavy ML jobs need disk/CPU headroom
        - A PostgreSQL cluster only opens with its own major version, so a newer database image refuses to start on an old cluster. Switch the database image tag to its `-upgrade` variant (e.g. `postgres:19-vectorchord1.5.0-upgrade`), activate once — it runs `pg_upgrade`, archives the old cluster as `…/AppData/immich/data/<old major>.bak` and logs "switch to the same tag without -upgrade" — then switch back to the plain tag and activate again. 14 → 19 keeps the data and libraries; delete the `.bak` folder once the library loads.
        - Immich 4 needs PostgreSQL 19 with VectorChord 1.5; older Immich releases need 14 with VectorChord 0.4.3, so change both together when moving between the two.

        ## Verification
        - UI loads; library visible; API key lists albums
      '';
    };
  };
}
