# Option helpers (fill-assist buttons and forms of the web UI); the scripts sit next to this file.
{lib, ...}: let
  scripts = ./.;

  mkHelper = {
    id,
    kind,
    script,
    label ? "Generate",
    description ? "",
    apply ? "set",
    inputs ? [],
  }:
    assert lib.assertMsg (kind == "button" || kind == "form")
    "neo.mkHelper ${id}: kind must be button|form";
    assert lib.assertMsg (apply == "set" || apply == "append")
    "neo.mkHelper ${id}: apply must be set|append";
    assert lib.assertMsg (kind != "button" || inputs == [])
    "neo.mkHelper ${id}: button kind must have empty inputs";
    assert lib.assertMsg (kind != "form" || inputs != [])
    "neo.mkHelper ${id}: form kind requires non-empty inputs";
    assert lib.assertMsg (script != null)
    "neo.mkHelper ${id}: script is required"; {
      inherit
        id
        kind
        script
        label
        description
        apply
        inputs
        ;
    };
in {
  libExtensions.helpers = {
    neo = {
      inherit mkHelper;
      helpers = {
        randomToken = mkHelper {
          id = "random-token";
          kind = "button";
          description = "Fill with a cryptographically random secret.";
          script = scripts + "/random-token.sh";
        };

        # For keys of exactly 32 hex characters (Activepieces AP_ENCRYPTION_KEY).
        randomToken32Hex = mkHelper {
          id = "random-token-32-hex";
          kind = "button";
          description = "Fill with 32 random hex characters (16 bytes).";
          script = scripts + "/random-token-32-hex.sh";
        };

        # For keys that must decode to 32 bytes (NetBird store.encryptionKey).
        randomKeyBase64 = mkHelper {
          id = "random-key-base64";
          kind = "button";
          description = "Fill with a random 32-byte key in base64.";
          script = scripts + "/random-key-base64.sh";
        };

        bcryptUser = mkHelper {
          id = "bcrypt-user";
          kind = "form";
          label = "Helper";
          description = "Fill this list entry with a username:bcrypt_hash line (htpasswd format, e.g. tinyauth or registry users). Use + Add for a new row first.";
          # apply stays "set" (not append): the UI applies to one list index via target.index.
          script = scripts + "/bcrypt-user.sh";
          inputs = [
            {
              name = "username";
              type = "str";
              label = "Username";
              required = true;
              placeholder = "alice";
            }
            {
              name = "password";
              type = "password";
              label = "Password";
              required = true;
            }
          ];
        };

        mkpasswdSha512 = mkHelper {
          id = "mkpasswd-sha512";
          kind = "form";
          label = "Helper";
          description = "Generate a SHA-512 crypt hash (mkpasswd -m sha-512).";
          script = scripts + "/mkpasswd-sha512.sh";
          inputs = [
            {
              name = "password";
              type = "password";
              label = "Password";
              required = true;
            }
          ];
        };
      };
    };
  };
}
