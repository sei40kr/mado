{
  inputs,
  pkgs,
  flake,
  ...
}:
let
  inherit (import ../crane.nix { inherit inputs pkgs flake; }) craneLib commonArgs cargoArtifacts;
in
craneLib.cargoTest (
  commonArgs
  // {
    inherit cargoArtifacts;
    # The integration tests run the real binaries.
    nativeBuildInputs = [
      pkgs.git
      pkgs.jujutsu
    ];
    # jj keeps per-repo secure config under $HOME, which the build sandbox leaves unwritable.
    preCheck = ''
      export HOME=$(mktemp -d)
    '';
  }
)
