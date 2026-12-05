{lib, ...}: let
  inherit ((import ./option.nix {inherit lib;}).libExtensions.option.neo) mkOption;
in {
  libExtensions.secrets = {
    neo = rec {
      secretsDir = "/run/neo-secrets";

      # A placeholder (encrypted secret) counts as filled in.
      isSet = v: v != null && v != "";

      requireSecrets = service: cfg:
        map (spec: let
          entry =
            {
              minLength = null;
              forbid = [];
              pattern = null;
              requirement = null;
              hint = "use the Generate helper";
            }
            // (
              if builtins.isString spec
              then {name = spec;}
              else spec
            );
          value = cfg.${entry.name};
          plain = isSet value && !secrets.isPlaceholder value;
          requirement =
            if entry.requirement != null
            then entry.requirement
            else if entry.minLength != null
            then "be at least ${toString entry.minLength} characters"
            else "be set";
        in {
          assertion =
            isSet value
            && (entry.minLength == null || secrets.isLongEnough entry.minLength value)
            && !(lib.elem value entry.forbid)
            && (entry.pattern == null || !plain || builtins.match entry.pattern value != null);
          message = "neo.services.${service}: ${entry.name} must ${requirement}${
            lib.optionalString (entry.forbid != []) " and not be ${lib.concatMapStringsSep " or " builtins.toJSON entry.forbid}"
          } when enabled (${entry.hint}).";
        });

      mkSecretOption = args: mkOption ({type = lib.types.str;} // args) // {secret = true;};

      secrets = rec {
        placeholderPrefix = "@NEO_SECRET:";

        mkPlaceholder = path: "${placeholderPrefix}${path}@";

        isPlaceholder = v: builtins.isString v && lib.hasPrefix placeholderPrefix v;

        # An encrypted value passes: only the real secret can be measured, at activation.
        isLongEnough = n: v: isPlaceholder v || builtins.stringLength v >= n;

        hasPlaceholder = v: builtins.isString v && lib.hasInfix "@NEO_SECRET" v;

        # RFC 4648 base64 of a (byte) string; nixpkgs lib has no toBase64.
        toBase64 = str: let
          inherit (lib) stringToCharacters concatStrings elemAt;
          inherit (lib.strings) charToInt;
          alphabet = stringToCharacters "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
          bytes = map charToInt (stringToCharacters str);
          len = builtins.length bytes;
          at = i:
            if i < len
            then elemAt bytes i
            else 0;
          chunk = i: let
            n = (at (i * 3)) * 65536 + (at (i * 3 + 1)) * 256 + (at (i * 3 + 2));
            c = k: elemAt alphabet (lib.mod (n / k) 64);
          in
            c 262144
            + c 4096
            + (
              if i * 3 + 1 < len
              then c 64
              else "="
            )
            + (
              if i * 3 + 2 < len
              then c 1
              else "="
            );
        in
          concatStrings (builtins.genList chunk ((len + 2) / 3));

        # Computed now for plain text, else a placeholder the renderer computes after filling it in.
        derived = fn: compute: text:
          if hasPlaceholder text
          then "@NEO_SECRET_${fn}:${toBase64 text}@"
          else compute text;
        sha256 = derived "SHA256" (builtins.hashString "sha256");
        base64 = derived "BASE64" toBase64;

        # SWAG's preStart rewrites proxy-confs/ from the store on every start, but leaves
        # nginx/neo-secrets/ alone, so secret lines go into a snippet there. A change restarts SWAG.
        swagSnippet = config: name: lines: let
          file = "neo-secrets/${name}.conf";
        in {
          templates."swag-${name}.conf" = {
            content = lines;
            owner = toString config.neo.core.uid;
            group = toString config.neo.core.gid;
            mode = "0440";
            copies = ["${config.neo.core.volumes.appdata}/swag/nginx/${file}"];
            # Only with SWAG on: the plugin-instances check (SWAG off) would
            # count docker-swag as a unit every copy shares.
            restartUnits = lib.optional (config.neo.services.swag.enabled or false) "docker-swag.service";
          };
          include = "include /config/nginx/${file};";
        };

        # For a placeholder the renderer inserts the JSON-escaped value ("</" escaped too).
        jsonString = v:
          if isPlaceholder v
          then "@NEO_SECRET_JSON:${lib.removeSuffix "@" (lib.removePrefix placeholderPrefix v)}@"
          else builtins.replaceStrings ["</"] ["<\\/"] (builtins.toJSON v);

        # For the deploy template's settings.nix, over settings.toml (the secrets file wins).
        # Only one of secrets.yaml (plain) and secrets.sops.yaml may exist.
        load = {
          plainFile ? null,
          sopsFile ? null,
        }: let
          exists = f: f != null && builtins.pathExists f;
          # `lib` here is plain nixpkgs lib, so take the reader from its file.
          inherit ((import ./secrets-yaml.nix {inherit lib;}).libExtensions.secrets-yaml.neo.secrets) readYaml;
          checkSegment = path: k:
            if builtins.match "[A-Za-z0-9._:-]+" k != null
            then k
            else throw "secrets: key `${k}` under ${lib.concatStringsSep "." path} may only use letters, digits and . _ : -";
          walk = leaf: path: v:
            if builtins.isAttrs v
            then lib.mapAttrs (k: walk leaf (path ++ [(checkSegment path k)])) v
            else leaf path v;
          plain =
            if exists plainFile
            then walk (_: v: v) [] (readYaml (builtins.readFile plainFile))
            else {};
          encrypted =
            if exists sopsFile
            then walk (path: _: mkPlaceholder (lib.concatStringsSep "/" path)) [] (readYaml (builtins.readFile sopsFile))
            else {};
        in
          if exists plainFile && exists sopsFile
          then throw "secrets: both secrets.yaml and secrets.sops.yaml exist; keep only one (neo secrets enable removes the plain file)"
          else {
            values = lib.recursiveUpdate plain encrypted;
            # Options to merge too; built here so they always match this neo version.
            settings = lib.optionalAttrs (exists sopsFile) {
              core.secrets = {
                backend = "sops";
                inherit sopsFile;
              };
            };
          };
      };
    };
  };
}
