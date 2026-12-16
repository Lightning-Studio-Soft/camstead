# Home Assistant for the MQTT QA (ha_qa.sh), from the repo's pinned nixpkgs.
# nixpkgs keeps a component's Python packages in `passthru.pythonPath` (the
# NixOS module sets PYTHONPATH from it), so this wrapper does the same.
#   nix build --impure --no-link --print-out-paths -f docs/qa/2026-10-12-mqtt/home-assistant.nix
let
  repo = builtins.getFlake (toString ../../..);
  pkgs = repo.inputs.nixpkgs.legacyPackages.${builtins.currentSystem};
  ha = pkgs.home-assistant.override {
    extraComponents = [
      "mqtt"
      "frontend"
      "onboarding"
      "config"
      "api"
      "person"
      "auth"
    ];
  };
in
pkgs.writeShellScriptBin "hass-qa" ''
  export PYTHONPATH=${ha.pythonPath}
  exec ${ha}/bin/hass "$@"
''
