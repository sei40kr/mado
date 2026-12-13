# Shared by the package and the cargo checks, so both build the same dependency artifacts.
{
  inputs,
  pkgs,
  flake,
}:
let
  inherit (pkgs) lib;
  craneLib = (inputs.crane.mkLib pkgs).overrideScope (
    _: _:
    lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
      stdenvSelector = p: p.stdenvAdapters.useMoldLinker p.stdenv;
    }
  );

  commonArgs = {
    # Keep insta's .snap files, which cleanCargoSource would drop.
    src = lib.cleanSourceWith {
      src = flake;
      filter = path: type: lib.hasSuffix ".snap" path || craneLib.filterCargoSources path type;
      name = "source";
    };
    strictDeps = true;
  };
in
{
  inherit craneLib commonArgs;
  cargoArtifacts = craneLib.buildDepsOnly commonArgs;
}
