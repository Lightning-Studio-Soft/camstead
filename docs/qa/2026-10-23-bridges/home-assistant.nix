# Home Assistant for the bridges' QA (homeassistant_qa.sh, part B), from the
# repo's pinned nixpkgs: the camera, stream, generic and go2rtc
# integrations, onboarding and the config-flow API. nixpkgs keeps a
# component's Python packages in `passthru.pythonPath` (the NixOS module
# sets PYTHONPATH from it), so this wrapper does the same, as the MQTT QA's.
#   nix build --impure --no-link --print-out-paths -f docs/qa/2026-10-23-bridges/home-assistant.nix
let
  repo = builtins.getFlake (toString ../../..);
  pkgs = repo.inputs.nixpkgs.legacyPackages.${builtins.currentSystem};
  ha = pkgs.home-assistant.override {
    extraComponents = [
      "api"
      "auth"
      "camera"
      "config"
      "frontend"
      "generic"
      "go2rtc"
      "http"
      "onboarding"
      "person"
      "stream"
      "websocket_api"
    ];
  };
in
pkgs.writeShellScriptBin "hass-qa" ''
  export PYTHONPATH=${ha.pythonPath}
  exec ${ha}/bin/hass "$@"
''
