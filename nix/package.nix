# MinBar as a Nix package: the same `make install` Homebrew runs, with the
# crates vendored from Cargo.lock. Private frameworks (SkyLight) are looked up
# at run time, so the macOS SDK is all the build links against.
{
  lib,
  stdenv,
  fetchurl,
  rustPlatform,
  cargo,
  rustc,
  zlib,
  sqlite,
}:

stdenv.mkDerivation (finalAttrs: {
  pname = "minbar";
  version = "0.3.0";

  src = lib.cleanSourceWith {
    src = ../.;
    filter =
      path: _type:
      let
        rel = lib.removePrefix (toString ../. + "/") (toString path);
      in
      !(
        lib.hasPrefix "build" rel
        || lib.hasPrefix "target" rel
        || lib.hasPrefix "result" rel
        || lib.hasPrefix ".claude" rel
        || rel == ".privacy-patterns"
      );
  };

  cargoDeps = rustPlatform.importCargoLock { lockFile = ../Cargo.lock; };

  simpleIcons = fetchurl {
    url = "https://registry.npmjs.org/simple-icons-font/-/simple-icons-font-16.32.0.tgz";
    hash = "sha256-umLXIBEDWUdVHbC4n02EgU2CCMjHsG8/SPPt44og/xE=";
  };

  nativeBuildInputs = [
    rustPlatform.cargoSetupHook
    cargo
    rustc
  ];

  # clawd writes its recoloured sprites with zlib; the bell reads the
  # notification database with SQLite. The SDK has neither to link against here.
  buildInputs = [
    zlib
    sqlite
  ];

  makeFlags = [
    "PREFIX=${placeholder "out"}"
    "SI_TARBALL=${finalAttrs.simpleIcons}"
  ];

  meta = {
    description = "A native macOS menu bar: app menus, workspaces, controls, a bell and clawd";
    homepage = "https://github.com/oauramos/minbar";
    license = with lib.licenses; [
      gpl3Only
      mit
    ];
    platforms = lib.platforms.darwin;
    mainProgram = "minbar";
  };
})
