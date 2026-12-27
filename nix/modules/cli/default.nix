# Neo CLI package (crane) and systemPackages for the homeserver.
#
# `self` is one store path for the whole flake. Interpolating it, or a
# subdirectory of it, makes a derivation depend on every tracked file.
# Each input below is a `cleanSourceWith` copy hashed only from the files
# its filter keeps. Templates, static files, and CSS are runtime wrapper
# inputs, so they do not rebuild the crate.
{
  lib,
  self,
  inputs,
  ...
}: let
  slice = import ./_slice.nix {inherit lib;};

  cliRoot = self + "/cli";

  # What rustc compiles: manifest, lockfile, Rust sources, and the Nix
  # extractors pulled in with include_str!.
  cargoSrc =
    slice "neo-cli-cargo" cliRoot (
      rel: rel == "src" || lib.hasPrefix "src/" rel
    ) (
      rel: base:
        rel
        == "Cargo.toml"
        || rel == "Cargo.lock"
        || (
          lib.hasPrefix "src/" rel
          && (lib.hasSuffix ".rs" base || lib.hasSuffix ".nix" base)
        )
    );

  # Tests and clippy also read fixtures next to the sources
  # (plugin_id_vectors.json via include_str!, templates/*.hbs from tests).
  cargoTestSrc =
    slice "neo-cli-cargo-test" cliRoot (
      rel: rel == "src" || lib.hasPrefix "src/" rel || rel == "templates" || lib.hasPrefix "templates/" rel
    ) (
      rel: base:
        rel
        == "Cargo.toml"
        || rel == "Cargo.lock"
        || lib.hasPrefix "src/" rel
        || (lib.hasPrefix "templates/" rel && lib.hasSuffix ".hbs" base)
    );

  templateDir =
    slice "neo-cli-templates" (cliRoot + "/templates") (
      rel: baseNameOf rel != "test"
    ) (
      _rel: base:
        lib.hasSuffix ".hbs" base
        || (lib.hasSuffix ".js" base && !lib.hasSuffix ".test.js" base)
    );

  staticSrc = slice "neo-cli-static" (cliRoot + "/static") (_rel: true) (
    _rel: base: base != "neo-ui.css" && !lib.hasSuffix ".test.js" base
  );

  crate = pkgs: rec {
    craneLib = inputs.crane.mkLib pkgs;
    common = {
      pname = "neo-unwrapped";
      version = "0.1.0";
      src = cargoSrc;
      nativeBuildInputs = [
        pkgs.pkg-config
        pkgs.git
      ];
      buildInputs = [pkgs.openssl];
      doCheck = false;
    };
    deps = craneLib.buildDepsOnly common;
    # Tests and clippy share the dependency build; only Cargo.lock matters to it.
    checkArgs =
      common
      // {
        src = cargoTestSrc;
        cargoArtifacts = deps;
      };
  };

  neoUnwrapped = pkgs: let
    inherit (crate pkgs) craneLib common deps;
  in
    craneLib.buildPackage (
      common
      // {
        cargoArtifacts = deps;
        inherit meta;
      }
    );

  meta = {
    description = "Neo CLI - Rust implementation for homeserver bootstrap";
    mainProgram = "neo";
  };

  packageWrapper = pkgs: cfg: neoWebCss: extraWrapArgs: let
    neoCli = cfg."neo-cli";
    inherit (neoCli) local server;
    defaults = pkgs.writeText "default-settings.toml" ''
      [neo-cli]
      neoInput = "${neoCli.neoInput}"
      template = "${neoCli.template}"
      repoUrl = "${neoCli.repoUrl}"
      defaultBranch = "${neoCli.defaultBranch}"
      rebuildBranchFormat = "${neoCli.rebuildBranchFormat}"
      [neo-cli.local]
      configPath = "${local.configPath}"
      neoInput = "${local.neoInput}"
      template = "${local.template}"
      [neo-cli.server]
      configPath = "${server.configPath}"
      neoInput = "${server.neoInput}"
      template = "${server.template}"
      [core.git]
      userName = ${builtins.toJSON cfg.core.git.userName}
      userEmail = ${builtins.toJSON cfg.core.git.userEmail}
      [disko]
      enabled = ${lib.boolToString cfg.disko.enabled}
    '';
    staticDir = pkgs.runCommand "neo-static" {} ''
      mkdir -p $out
      cp -a ${staticSrc}/. $out/
      chmod -R u+w $out
      rm -f $out/neo-ui.css
      cp ${neoWebCss}/neo-ui.css $out/neo-ui.css
    '';
    unwrapped = neoUnwrapped pkgs;
    # neo restore on a bare NixOS installer / a client laptop, and neo
    # bootstrap's password hashes and web check (after the system's own tools
    # on PATH).
    restoreTools = with pkgs; [git rsync openssh efibootmgr gnutar nixos-anywhere restic age websocat mkpasswd curl];
  in
    pkgs.runCommand "neo-0.1.0" {
      nativeBuildInputs = [pkgs.makeWrapper pkgs.installShellFiles];
      passthru = {inherit unwrapped cargoSrc;};
      inherit meta;
    } ''
      mkdir -p $out/bin
      makeWrapper ${unwrapped}/bin/neo $out/bin/neo \
        --inherit-argv0 \
        --set TEMPLATE_DIR ${templateDir} \
        --set STATIC_DIR ${staticDir} \
        --set DEFAULT_SETTINGS_PATH ${defaults} \
        --set-default SOPS_BINARY_PATH ${pkgs.sops}/bin/sops \
        --set NEO_PACKAGE $out \
        --suffix PATH : ${pkgs.lib.makeBinPath restoreTools} ${extraWrapArgs}
      # Tab completion under share/: NixOS (systemPackages), nix profile,
      # home-manager and the dev shell (XDG_DATA_DIRS, FPATH for zsh) pick it up.
      installShellCompletion --cmd neo \
        --bash <(${unwrapped}/bin/neo completions bash) \
        --zsh <(${unwrapped}/bin/neo completions zsh) \
        --fish <(${unwrapped}/bin/neo completions fish)
    '';
  cfgPackage = self.nixosConfigurations.homeserver.config.neo;
in {
  perSystem = {
    pkgs,
    config,
    ...
  }: {
    packages.neo = packageWrapper pkgs cfgPackage config.packages.neo-web-css (let
      runtime = config.packages.neo-vm-runtime;
      plain = builtins.unsafeDiscardStringContext;
    in "--set NEO_VM_RUNTIME_DRV ${plain runtime.drvPath} --set NEO_VM_RUNTIME_OUT ${plain runtime.outPath}");
    packages.neo-server = packageWrapper pkgs cfgPackage config.packages.neo-web-css "";
    packages.default = config.packages.neo;
    # `nix flake check` (and so `just check`) runs the Rust tests and clippy.
    checks = let
      inherit (crate pkgs) craneLib checkArgs;
    in {
      cli-tests = craneLib.cargoTest (checkArgs // {doCheck = true;});
      cli-clippy = craneLib.cargoClippy (checkArgs
        // {
          cargoClippyExtraArgs = "--all-targets -- -D warnings";
        });
    };
  };
  flake.modules.nixos.cli = {
    lib,
    pkgs,
    config,
    ...
  }: {
    config = let
      cfg = config.neo;
      system = pkgs.stdenv.hostPlatform.system;
      neoWebCss = self.packages.${system}.neo-web-css;
      neoCli = packageWrapper pkgs cfg neoWebCss "";
    in {
      environment.systemPackages = [
        neoCli
        pkgs.git
        pkgs.nix
        pkgs.nixos-install-tools
        pkgs.coreutils
        pkgs.lazygit
        pkgs.vim
      ];
    };
  };
}
