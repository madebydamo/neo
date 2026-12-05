{inputs, ...}: {
  flake.modules.nixos.hermes-dependencies = {
    imports = [
      inputs.hermes-agent.nixosModules.default
    ];
  };
}
