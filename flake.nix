{
  description = "Activity Manager — native GPU-accelerated system monitor built with Rust and GPUI";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
    }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
        "x86_64-darwin"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;
      pkgsFor =
        system:
        import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          rustToolchain = pkgs.rust-bin.stable.latest.default;
          rustPlatform = pkgs.makeRustPlatform {
            cargo = rustToolchain;
            rustc = rustToolchain;
          };
          compatArgs = {
            libx11 = pkgs.libx11 or pkgs.xorg.libX11;
            libxcb = pkgs.libxcb or pkgs.xorg.libxcb;
            xkeyboardConfig = pkgs.xkeyboard-config or pkgs.xkeyboard_config;
          };
          activity-manager-bin = pkgs.callPackage ./nix/package-bin.nix compatArgs;
          activity-manager =
            if isLinux then
              pkgs.callPackage ./nix/package.nix (compatArgs // { inherit rustPlatform; })
            else
              activity-manager-bin;
        in
        {
          inherit activity-manager activity-manager-bin;
          default = activity-manager;
        }
      );

      apps = forAllSystems (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/activity-manager";
          meta = self.packages.${system}.default.meta;
        };
        activity-manager-bin = {
          type = "app";
          program = "${self.packages.${system}.activity-manager-bin}/bin/activity-manager";
          meta = self.packages.${system}.activity-manager-bin.meta;
        };
      });

      overlays.default = final: _prev: {
        activity-manager = self.packages.${final.stdenv.hostPlatform.system}.activity-manager;
        activity-manager-bin = self.packages.${final.stdenv.hostPlatform.system}.activity-manager-bin;
      };

      devShells = forAllSystems (
        system:
        let
          pkgs = pkgsFor system;
          rustDevToolchain = pkgs.rust-bin.stable.latest.default.override {
            extensions = [
              "clippy"
              "rust-src"
              "rustfmt"
            ];
          };
          linuxLibs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
            pkgs.fontconfig
            pkgs.freetype
            pkgs.libGL
            (pkgs.libx11 or pkgs.xorg.libX11)
            (pkgs.libxcb or pkgs.xorg.libxcb)
            pkgs.libxkbcommon
            pkgs.vulkan-loader
            pkgs.wayland
          ];
        in
        {
          default = pkgs.mkShell {
            nativeBuildInputs = [
              rustDevToolchain
              pkgs.pkg-config
            ];

            buildInputs = linuxLibs;

            LD_LIBRARY_PATH = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
              pkgs.lib.makeLibraryPath linuxLibs
            );
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
