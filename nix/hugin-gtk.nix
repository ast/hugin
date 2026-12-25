# The GTK client.
{
  lib,
  rustPlatform,
  pkg-config,
  cmake,
  wrapGAppsHook4,
  gtk4,
  libepoxy,
  libGL,
  alsa-lib,
  aws-lc,
}:

rustPlatform.buildRustPackage {
  pname = "hugin-gtk";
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
    wrapGAppsHook4
  ];
  # cmake is for that build script only, not for this package.
  dontUseCmakeConfigure = true;
  buildInputs = [
    gtk4
    libepoxy
    alsa-lib
    # For TLS when fetching space weather: nixpkgs has the Rust binding
    # use the system's library instead of compiling its own.
    aws-lc
  ];

  cargoBuildFlags = [ "--package=hugin-gtk" ];
  doCheck = false;

  postInstall = ''
    install -Dm644 crates/hugin-gtk/data/se.hugin.Gtk.desktop -t $out/share/applications
    install -Dm644 crates/hugin-gtk/data/se.hugin.Gtk.svg -t $out/share/icons/hicolor/scalable/apps
    install -Dm644 crates/hugin-gtk/data/se.hugin.Gtk.png -t $out/share/icons/hicolor/256x256/apps
  '';

  # libepoxy opens libGL by name at run time.
  preFixup = ''
    gappsWrapperArgs+=(--prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libGL ]})
  '';

  meta = {
    description = "Hugin SDR client: spectrum, waterfall and audio from a Hugin engine";
    homepage = "https://github.com/ast/hugin";
    mainProgram = "hugin-gtk";
    platforms = lib.platforms.linux;
  };
}
