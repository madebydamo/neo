{...}: {
  flake.modules.nixos.swag-not-found = {
    config,
    lib,
    ...
  }:
    with lib; let
      cfg = config.neo.services.swag;
      ppContainerPort = toString lib.neo.httpsProxyProtocolContainerPort;
      neoHome =
        if cfg.domain == null
        then "/"
        else "https://neo.${cfg.domain}";
      defaultConf =
        replaceStrings
        ["__PP_PORT__"]
        [ppContainerPort]
        (builtins.readFile ./not-found/default.conf);
      pages = ./not-found/p;
      indexHtml = replaceStrings ["__NEO_HOME__"] [neoHome] (builtins.readFile (pages + "/index.html"));
    in {
      config = mkIf cfg.enabled {
        neo.core.swag.configFiles = {
          "nginx/site-confs/default.conf" = defaultConf;
          "www/neo-404/p/index.html" = indexHtml;
        };
      };
    };
}
