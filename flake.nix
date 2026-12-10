{
  description = "MinBar: a native macOS menu bar";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs: rec {
        minbar = pkgs.callPackage ./nix/package.nix { };
        default = minbar;
      });

      homeManagerModules = rec {
        minbar = import ./nix/hm-module.nix self;
        default = minbar;
      };

      checks = forAll (pkgs: {
        build = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });

      # `nix develop`: the toolchain `cargo xtask` and `cargo xtask check` use.
      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
          ];
          # What the package links against (nix/package.nix), else -lz fails.
          buildInputs = with pkgs; [
            zlib
            sqlite
          ];
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt-rfc-style);
    };
}
