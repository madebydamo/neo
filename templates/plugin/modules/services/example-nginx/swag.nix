# HTTPS vhost for the second example: https://<subdomain>.<domain> → http://<name>:8080.
# Do not re-set the headers or timeouts that proxy.conf already sets.
{...}: {
  neoPlugin.modules.example-nginx-swag = {
    config,
    lib,
    plugin,
    ...
  }: let
    name = plugin.name "example-nginx";
    cfg = config.neo.services.${name};
  in {
    config.neo.services.${name}.proxyConf = lib.mkDefault (lib.neo.mkSubdomainProxyConf {
      inherit config cfg;
      upstream = name;
      port = cfg.port;
    });
  };
}
