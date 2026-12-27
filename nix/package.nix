{
  lib,
  rustPlatform,
  fetchurl,
  symlinkJoin,
  writers,
  cmake,
  curl,
  makeWrapper,
  meson,
  nasm,
  ninja,
  perl,
  pkg-config,
  python3,
  alsa-lib,
  alsa-plugins,
  fontconfig,
  libGL,
  libxcb,
  libxkbcommon,
  openssl,
  pipewire,
  vulkan-loader,
  wayland,
  deno,
  electron_45,
}:
let
  root = ../.;

  # What libmpv is built from. The list is the one of build.sh, which takes a file that is there already
  sources =
    map
      (
        line:
        let
          parts = lib.splitString " " line;
        in
        {
          sha256 = lib.elemAt parts 1;
          url = lib.elemAt parts 2;
        }
      )
      (
        lib.filter (line: line != "" && !lib.hasPrefix "#" line) (
          lib.splitString "\n" (builtins.readFile ../crates/mpv/sources.txt)
        )
      );

  # What Avocado would download is made for other distributions, and doesn't start on NixOS
  tools = writers.writeJSON "avocado-tools.json" {
    deno = {
      inherit (deno) version;
      program = lib.getExe deno;
    };
    electron = {
      inherit (electron_45) version;
      program = lib.getExe electron_45;
    };
  };

  # Outside NixOS, ALSA would look for the way to PipeWire or PulseAudio in the wrong place
  soundPlugins = symlinkJoin {
    name = "avocado-alsa-plugins";
    paths = [
      alsa-plugins
      pipewire
    ];
    stripPrefix = "/lib/alsa-lib";
  };
in
rustPlatform.buildRustPackage {
  pname = "avocado";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../LICENSE
      ../THIRD-PARTY.md
      ../assets
      ../crates
      ../packaging
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "--package=avocado" ];

  nativeBuildInputs = [
    cmake
    curl
    makeWrapper
    meson
    nasm
    ninja
    perl
    pkg-config
    python3
    # On the module path, since Meson uses its own Python
    python3.pkgs.jinja2
  ];
  buildInputs = [
    alsa-lib
    fontconfig
    libxcb
    libxkbcommon
    openssl
  ];
  # Cargo starts them, where they are needed
  dontUseCmakeConfigure = true;
  dontUseMesonConfigure = true;
  dontUseNinjaBuild = true;
  dontUseNinjaCheck = true;
  dontUseNinjaInstall = true;

  # nixpkgs asks for its own versions of these. SQLCipher encrypts the databases, so it stays the one that is tested. AWS-LC has the same
  # names as OpenSSL, and only the one that is built here gives them a prefix
  preBuild = ''
    unset LIBSQLITE3_SYS_USE_PKG_CONFIG AWS_LC_SYS_USE_SYSTEM
    mkdir -p target/libmpv/downloads
    ${lib.concatMapStringsSep "\n" (
      source: "ln -s ${fetchurl source} target/libmpv/downloads/${source.sha256}"
    ) sources}
  '';

  # The tests need the network and a sound device
  doCheck = false;

  postInstall = ''
    install -D -m 644 -t $out/share/applications packaging/avocado.desktop
    sed -i /AppImage/d $out/share/applications/avocado.desktop
    install -D -m 644 assets/icon.svg $out/share/icons/hicolor/scalable/apps/avocado.svg
    install -D -m 644 -t $out/share/doc/avocado LICENSE THIRD-PARTY.md
  '';
  # These are only looked for while it runs
  postFixup = ''
    patchelf --add-rpath ${
      lib.makeLibraryPath [
        fontconfig
        libGL
        vulkan-loader
        wayland
      ]
    } $out/bin/avocado
    wrapProgram $out/bin/avocado \
      --set AVOCADO_TOOLS ${tools} \
      --set-default ALSA_PLUGIN_DIR ${soundPlugins}
  '';

  meta = {
    description = "Desktop player for YouTube Music and your own music server";
    homepage = "https://github.com/Avocado-Desktop/app";
    license = lib.licenses.gpl3Plus;
    mainProgram = "avocado";
    platforms = [ "x86_64-linux" ];
  };
}
