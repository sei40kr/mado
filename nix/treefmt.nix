_: {
  projectRootFile = "flake.nix";

  programs = {
    nixfmt.enable = true;
    rustfmt = {
      enable = true;
      # Match Cargo.toml so treefmt and `cargo fmt` agree.
      edition = "2024";
    };
  };
}
