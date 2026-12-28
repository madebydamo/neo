{lib}: cfg: let
  servers = lib.filterAttrs (_: s: s.enabled) cfg.servers;
  single = lib.optionalAttrs (!builtins.elem cfg.remoteAddr [null ""]) {
    default =
      {setting = "neo.services.rathole";}
      // lib.mapAttrs (_: v:
        if v == null
        then ""
        else v) (lib.getAttrs ["remoteAddr" "port" "name" "token" "certificateOnly" "extraServices"] cfg);
  };
  named = single // lib.mapAttrs (id: s: s // {setting = "neo.services.rathole.servers.${id}";}) servers;
in
  if servers == {}
  then lib.mapAttrs' (_: lib.nameValuePair "rathole") single
  else lib.mapAttrs' (id: lib.nameValuePair "rathole-${id}") named
