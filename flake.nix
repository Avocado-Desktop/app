{
  description = "Avocado, a desktop player for YouTube Music and your own music server";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
      inherit (nixpkgs) lib;
      avocado = pkgs.callPackage ./nix/package.nix { };
    in
    {
      packages.${system} = {
        default = avocado;
        inherit avocado;
      };
      apps.${system}.default = {
        type = "app";
        program = lib.getExe avocado;
        inherit (avocado) meta;
      };
      overlays.default = final: _: { avocado = final.callPackage ./nix/package.nix { }; };
      homeModules.default = import ./nix/home.nix self;

      devShells.${system}.default = pkgs.mkShell {
        inputsFrom = [ avocado ];
        packages = [
          pkgs.clippy
          pkgs.rustfmt
          pkgs.rust-analyzer
        ];
        # What the package gets into its rpath
        LD_LIBRARY_PATH = lib.makeLibraryPath [
          pkgs.libGL
          pkgs.vulkan-loader
          pkgs.wayland
        ];
      };

      checks.${system} = {
        inherit avocado;
        starts = pkgs.runCommand "avocado-starts" { } ''
          ${lib.getExe avocado} --version | grep -F ${avocado.version} > $out
        '';
        home =
          let
            home = lib.evalModules {
              modules = [
                self.homeModules.default
                {
                  options.home.packages = lib.mkOption { type = lib.types.listOf lib.types.package; };
                  config = {
                    _module.args = { inherit pkgs; };
                    programs.avocado.enable = true;
                  };
                }
              ];
            };
          in
          assert home.config.home.packages == [ avocado ];
          pkgs.emptyFile;
      };
      formatter.${system} = pkgs.nixfmt;
    };
}
