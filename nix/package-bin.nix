{
  lib,
  stdenvNoCC,
  fetchurl,
  makeWrapper,
  autoPatchelfHook ? null,
  _7zz ? null,
  fontconfig ? null,
  freetype ? null,
  libGL ? null,
  libx11 ? null,
  libxcb ? null,
  libxkbcommon ? null,
  stdenv,
  vulkan-loader ? null,
  wayland ? null,
  xkeyboardConfig ? null,
}:

let
  release = lib.importJSON ./release.json;
  inherit (release) version hashes;
  system = stdenvNoCC.hostPlatform.system;

  sources = {
    x86_64-linux = {
      url = "https://github.com/ariqpradipa/activity-manager/releases/download/v${version}/Activity-Manager-${version}-linux-x86_64.tar.gz";
      hash = hashes.x86_64-linux;
    };
    aarch64-linux = {
      url = "https://github.com/ariqpradipa/activity-manager/releases/download/v${version}/Activity-Manager-${version}-linux-arm64.tar.gz";
      hash = hashes.aarch64-linux;
    };
    aarch64-darwin = {
      url = "https://github.com/ariqpradipa/activity-manager/releases/download/v${version}/Activity-Manager-${version}-macos-arm64.dmg";
      hash = hashes.aarch64-darwin;
    };
    x86_64-darwin = {
      url = "https://github.com/ariqpradipa/activity-manager/releases/download/v${version}/Activity-Manager-${version}-macos-x86_64.dmg";
      hash = hashes.x86_64-darwin;
    };
  };

  sourceSpec =
    sources.${system} or (throw "Unsupported system for activity-manager-bin: ${system}");

  linuxRuntimeLibs = [
    fontconfig
    freetype
    libGL
    libx11
    libxcb
    libxkbcommon
    stdenv.cc.cc.lib
    vulkan-loader
    wayland
  ];
in
stdenvNoCC.mkDerivation {
  pname = "activity-manager-bin";
  inherit version;

  src = fetchurl {
    inherit (sourceSpec) url hash;
  };

  nativeBuildInputs =
    [ makeWrapper ]
    ++ lib.optionals stdenvNoCC.hostPlatform.isLinux [ autoPatchelfHook ]
    ++ lib.optionals stdenvNoCC.hostPlatform.isDarwin [ _7zz ];

  buildInputs = lib.optionals stdenvNoCC.hostPlatform.isLinux linuxRuntimeLibs;

  dontConfigure = true;
  dontBuild = true;

  unpackPhase =
    if stdenvNoCC.hostPlatform.isDarwin then
      ''
        runHook preUnpack
        7zz x "$src" -xr!Applications >/dev/null
        if [ -z "$(find . -maxdepth 3 -type d -name 'Activity Manager.app' | head -n 1)" ]; then
          for img in *.apfs *.hfs; do
            if [ -f "$img" ]; then
              7zz x "$img" -xr!Applications >/dev/null
            fi
          done
        fi
        runHook postUnpack
      ''
    else
      ''
        runHook preUnpack
        tar -xzf "$src"
        runHook postUnpack
      '';

  installPhase =
    if stdenvNoCC.hostPlatform.isDarwin then
      ''
        runHook preInstall
        app_bundle="$(find . -maxdepth 3 -type d -name 'Activity Manager.app' | head -n 1)"
        if [ -z "$app_bundle" ]; then
          echo "Activity Manager.app not found in extracted DMG" >&2
          exit 1
        fi
        mkdir -p "$out/Applications" "$out/bin"
        cp -R "$app_bundle" "$out/Applications/Activity Manager.app"
        makeWrapper "$out/Applications/Activity Manager.app/Contents/MacOS/Activity Manager" \
          "$out/bin/activity-manager"
        runHook postInstall
      ''
    else
      ''
        runHook preInstall
        pkg_dir="$(find . -maxdepth 2 -type d -name 'Activity-Manager-*' | head -n 1)"
        if [ -z "$pkg_dir" ]; then
          echo "Extracted release directory not found" >&2
          exit 1
        fi
        install -Dm755 "$pkg_dir/activity-manager" "$out/bin/activity-manager"
        install -Dm644 "$pkg_dir/dev.activitymanager.ActivityManager.desktop" \
          "$out/share/applications/dev.activitymanager.ActivityManager.desktop"
        install -Dm644 "$pkg_dir/dev.activitymanager.ActivityManager.png" \
          "$out/share/icons/hicolor/512x512/apps/dev.activitymanager.ActivityManager.png"
        install -Dm644 "$pkg_dir/LICENSE" \
          "$out/share/licenses/activity-manager/LICENSE"
        runHook postInstall
      '';

  postFixup = lib.optionalString stdenvNoCC.hostPlatform.isLinux ''
    wrapProgram "$out/bin/activity-manager" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath linuxRuntimeLibs}" \
      --set-default XKB_CONFIG_ROOT "${xkeyboardConfig}/share/X11/xkb"
  '';

  meta = {
    description = "Native GPU-accelerated system monitor built with Rust and GPUI (pre-built release)";
    homepage = "https://github.com/ariqpradipa/activity-manager";
    license = lib.licenses.gpl3Plus;
    mainProgram = "activity-manager";
    platforms = builtins.attrNames sources;
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
