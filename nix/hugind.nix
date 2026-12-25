# The engine and its command-line client: what a machine with a receiver
# and no screen needs. No GTK.
{
  lib,
  rustPlatform,
  pkg-config,
  cmake,
  airspy,
  airspyhf,
  alsa-lib,
  aws-lc,
}:

rustPlatform.buildRustPackage {
  pname = "hugind";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    # The Opus binding compiles the libopus it carries.
    cmake
  ];
  # cmake is for that build script only, not for this package.
  dontUseCmakeConfigure = true;
  buildInputs = [
    airspy
    airspyhf
    # hugin-ctl listen plays through the sound card.
    alsa-lib
    # For TLS when fetching space weather: nixpkgs has the Rust binding
    # use the system's library instead of compiling its own.
    aws-lc
  ];

  cargoBuildFlags = [
    "--package=hugind"
    "--package=hugin-ctl"
  ];

  # The tests are the flake's check, run once for the whole workspace; here
  # they would also be run when cross-compiling, where they cannot.
  doCheck = false;

  meta = {
    description = "Hugin SDR engine daemon and its command-line client";
    homepage = "https://github.com/ast/hugin";
    mainProgram = "hugind";
    platforms = lib.platforms.linux;
  };
}
