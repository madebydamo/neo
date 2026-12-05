# route_localnet for lib.neo.mkDockerToLocalhostForward. One definition: a sysctl
# set by several modules (neo, hermes) conflicts.
{...}: {
  flake.modules.nixos.docker-to-localhost-sysctl = {
    boot.kernel.sysctl."net.ipv4.conf.all.route_localnet" = true;
  };
}
