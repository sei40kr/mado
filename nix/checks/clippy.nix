{
  inputs,
  pkgs,
  flake,
  ...
}:
let
  inherit (import ../crane.nix { inherit inputs pkgs flake; }) craneLib commonArgs cargoArtifacts;
in
craneLib.cargoClippy (
  commonArgs
  // {
    inherit cargoArtifacts;
    cargoClippyExtraArgs = "--all-targets -- --deny warnings";
  }
)
