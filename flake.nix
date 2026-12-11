{
  # NORE-500: noren for Nix on macOS: the release app (universal), and a nix-darwin module that
  # starts it at login. `nix run github:chauveaul/Noren`, or in a nix-darwin config:
  #   inputs.noren.url = "github:chauveaul/Noren";
  #   modules = [ noren.darwinModules.default { services.noren.enable = true; } ];
  # The release workflow updates `version` and `hash` (scripts/bump-flake.sh).
  description = "noren: a waybar-compatible status bar for macOS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs = { self, nixpkgs }:
    let
      version = "1.0.0-rc.1";
      hash = "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
      systems = [ "aarch64-darwin" "x86_64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAll (pkgs: rec {
        noren = pkgs.stdenvNoCC.mkDerivation {
          pname = "noren";
          inherit version;
          src = pkgs.fetchurl {
            url = "https://github.com/chauveaul/Noren/releases/download/v${version}/noren_${version}_darwin_universal.app.zip";
            inherit hash;
          };
          nativeBuildInputs = [ pkgs.unzip ];
          sourceRoot = ".";
          # The app is signed; patching or stripping it would break the signature.
          dontFixup = true;
          installPhase = ''
            runHook preInstall
            mkdir -p $out/Applications $out/bin
            cp -R Noren.app $out/Applications/
            ln -s $out/Applications/Noren.app/Contents/MacOS/noren $out/bin/noren
            runHook postInstall
          '';
          meta = with pkgs.lib; {
            description = "A waybar-compatible status bar for macOS";
            homepage = "https://github.com/chauveaul/Noren";
            license = licenses.mit;
            platforms = systems;
            mainProgram = "noren";
            sourceProvenance = [ sourceTypes.binaryNativeCode ];
          };
        };
        default = noren;
      });

      darwinModules.default = { config, lib, pkgs, ... }:
        let cfg = config.services.noren;
        in {
          options.services.noren = {
            enable = lib.mkEnableOption "noren, the waybar-compatible status bar";
            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.stdenv.hostPlatform.system}.noren;
              description = "The noren package to run.";
            };
          };
          config = lib.mkIf cfg.enable {
            environment.systemPackages = [ cfg.package ];
            # Same as `noren login-item enable`: restart after a crash, not after `noren quit`.
            launchd.user.agents.noren.serviceConfig = {
              ProgramArguments = [ "${cfg.package}/Applications/Noren.app/Contents/MacOS/noren" ];
              RunAtLoad = true;
              KeepAlive.SuccessfulExit = false;
              ThrottleInterval = 10;
              ProcessType = "Interactive";
            };
          };
        };
    };
}
