{
  inputs,
  pkgs,
  flake,
  ...
}:
let
  inherit (import ./crane.nix { inherit inputs pkgs flake; }) craneLib commonArgs cargoArtifacts;
in
craneLib.buildPackage (
  commonArgs
  // {
    inherit cargoArtifacts;
    meta = {
      description = "A Magit-style TUI for git and jj";
      homepage = "https://github.com/sei40kr/mado";
      license = pkgs.lib.licenses.mit;
      mainProgram = "mado";
    };
  }
)
