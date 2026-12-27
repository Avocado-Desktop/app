# For Home Manager. Avocado writes its settings itself, so there are none here.
self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.avocado;
in
{
  options.programs.avocado = {
    enable = lib.mkEnableOption "Avocado, a music player";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalMD "the package of this flake";
      description = "The Avocado to install.";
    };
  };
  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
  };
}
