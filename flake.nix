{
  description = "Hugin: SDR signal monitoring (engine daemon + GTK4 client)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      lib = nixpkgs.lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      # For a NixOS configuration: the packages built against its own
      # nixpkgs, whatever the machine it is built on.
      overlays.default = final: _prev: {
        hugind = final.callPackage ./nix/hugind.nix { };
        hugin-gtk = final.callPackage ./nix/hugin-gtk.nix { };
      };

      nixosModules.default = {
        imports = [ ./nix/module.nix ];
        nixpkgs.overlays = [ self.overlays.default ];
      };

      packages = forAllSystems (
        pkgs:
        {
          hugind = pkgs.callPackage ./nix/hugind.nix { };
          hugin-gtk = pkgs.callPackage ./nix/hugin-gtk.nix { };
          default = self.packages.${pkgs.stdenv.hostPlatform.system}.hugin-gtk;
        }
        // lib.optionalAttrs (pkgs.stdenv.hostPlatform.system == "x86_64-linux") {
          # The engine for an aarch64 machine, cross-compiled here: minutes,
          # where building it under emulation takes hours.
          hugind-aarch64 = pkgs.pkgsCross.aarch64-multiplatform.callPackage ./nix/hugind.nix { };
        }
      );

      checks = forAllSystems (pkgs: {
        # The workspace's tests, as `cargo test --workspace` runs them.
        tests = (pkgs.callPackage ./nix/hugin-gtk.nix { }).overrideAttrs (old: {
          pname = "hugin-tests";
          buildInputs = old.buildInputs ++ [
            pkgs.airspy
            pkgs.airspyhf
          ];
          cargoBuildFlags = [ "--workspace" ];
          cargoTestFlags = [ "--workspace" ];
          doCheck = true;
          postInstall = "";
        });
      });

      devShells = forAllSystems (
        pkgs:
        let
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
          default = pkgs.mkShell {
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
        }
      );
    };
}
