# neo.exposure.report (nix/modules/core/exposure.nix).
{neoFlake}: let
  inherit (import ./extract_lib.nix {inherit neoFlake;}) neoConfig tryOr;
in
  tryOr {} (neoConfig.exposure.report or {})
