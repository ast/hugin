{
  description = "Hugin: SDR signal monitoring (engine daemon + GTK4 client)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      lib = pkgs.lib;

      # Libraries that are dlopen()ed at runtime (GL through libepoxy,
      # Wayland by GTK) and so are not found through the binary's RPATH
      # when running straight out of target/.
      runtimeLibs = [
        pkgs.libGL
        pkgs.wayland
        pkgs.libxkbcommon
      ];
    in
    {
      devShells.${system}.default = pkgs.mkShell {
        nativeBuildInputs = [
          pkgs.cargo
          pkgs.rustc
          pkgs.clippy
          pkgs.rustfmt
          pkgs.rust-analyzer
          pkgs.pkg-config
          # For scripts/profile.sh.
          pkgs.perf
        ];

        buildInputs = [
          pkgs.gtk4
          pkgs.libepoxy
          pkgs.airspy
          pkgs.airspyhf
          pkgs.libusb1
          pkgs.alsa-lib
          pkgs.libopus
          pkgs.gsettings-desktop-schemas
        ];

        RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;

        shellHook = ''
          export XDG_DATA_DIRS="$GSETTINGS_SCHEMAS_PATH''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
        '';
      };
    };
}
