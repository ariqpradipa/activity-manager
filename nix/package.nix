{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  fontconfig,
  freetype,
  libGL,
  libx11,
  libxcb,
  libxkbcommon,
  vulkan-loader,
  wayland,
  xkeyboardConfig,
}:

let
  cargoToml = lib.importTOML ../Cargo.toml;

  runtimeLibs = [
    fontconfig
    freetype
    libGL
    libx11
    libxcb
    libxkbcommon
    vulkan-loader
    wayland
  ];
in
rustPlatform.buildRustPackage {
  pname = "activity-manager";
  version = cargoToml.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../build.rs
      ../LICENSE
      ../src
      ../benches
      ../tests
      ../assets
      ../packaging
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];

  buildInputs = runtimeLibs;

  # Run unit tests inside the Nix build sandbox; `tests/system_integration.rs`
  # inspects live host processes and mounted volumes outside a PID namespace.
  cargoTestFlags = [ "--lib" ];

  postInstall = ''
    install -Dm644 packaging/linux/dev.activitymanager.ActivityManager.desktop \
      "$out/share/applications/dev.activitymanager.ActivityManager.desktop"
    install -Dm644 assets/icon.png \
      "$out/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png"
    install -Dm644 LICENSE \
      "$out/share/licenses/activity-manager/LICENSE"

    wrapProgram "$out/bin/activity-manager" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibs}" \
      --set-default XKB_CONFIG_ROOT "${xkeyboardConfig}/share/X11/xkb"
  '';

  meta = {
    description = "Native GPU-accelerated system monitor built with Rust and GPUI";
    homepage = "https://github.com/ariqpradipa/activity-manager";
    license = lib.licenses.gpl3Plus;
    mainProgram = "activity-manager";
    platforms = lib.platforms.linux;
  };
}
