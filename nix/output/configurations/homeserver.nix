{
  config,
  self,
  ...
}: {
  configurations.nixos.homeserver.modules = [
    config.devices.vm
    self.nixosModules.base
  ];
}
