{ inputs, pkgs, ... }:
let
  inherit (pkgs) lib;
  pre-commit-check = import ./checks/pre-commit-check.nix { inherit inputs pkgs; };
  mkShell =
    if pkgs.stdenv.hostPlatform.isLinux then
      pkgs.mkShell.override { stdenv = pkgs.stdenvAdapters.useMoldLinker pkgs.stdenv; }
    else
      pkgs.mkShell;
in
mkShell {
  packages = [
    pkgs.rustc
    pkgs.cargo
    pkgs.clippy
    pkgs.rustfmt
    pkgs.rust-analyzer
    pkgs.cargo-insta
    pkgs.sccache
    # The integration tests run the real binaries.
    pkgs.git
    pkgs.jujutsu
    # demo/record.sh records docs/demo.gif, in the fonts demo/demo.tape names.
    pkgs.vhs
    pkgs.jetbrains-mono
    pkgs.dejavu_fonts
  ];

  env = {
    RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
    RUSTC_WRAPPER = lib.getExe pkgs.sccache;
  };

  shellHook = ''
    ${pre-commit-check.shellHook}
  '';
}
