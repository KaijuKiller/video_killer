{
  description = "video_killer: terminal media browser with an audio player and visualizer, powered by VLC";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      # One build per flavour; `offline` runs VLC with networking off.
      mk = pkgs: { offline ? false }:
        pkgs.rustPlatform.buildRustPackage {
          pname = if offline then "video_killer_offline" else "video_killer";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = pkgs.lib.cleanSource ./.;
          cargoLock.lockFile = ./Cargo.lock;
          buildFeatures = pkgs.lib.optional offline "offline";
          nativeBuildInputs = [ pkgs.makeWrapper ];
          # video_killer runs VLC as a separate program, found on PATH.
          postInstall = ''
            ${pkgs.lib.optionalString offline "mv $out/bin/video_killer $out/bin/video_killer_offline"}
            for b in $out/bin/*; do
              wrapProgram "$b" --prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.vlc ]}
            done
          '' + pkgs.lib.optionalString pkgs.stdenv.isLinux ''
            install -Dm644 -t $out/share/applications packaging/linux/${if offline then "video_killer_offline" else "video_killer"}.desktop
            mkdir -p $out/share/icons
            cp -r assets/icons/hicolor $out/share/icons/
          '';
          meta = {
            description = "Terminal media browser with an audio player and visualizer";
            homepage = "https://github.com/KaijuKiller/video_killer";
            license = with pkgs.lib.licenses; [ mit asl20 ];
            mainProgram = if offline then "video_killer_offline" else "video_killer";
            platforms = systems;
          };
        };
    in
    {
      packages = forAll (pkgs: {
        default = mk pkgs { };
        video_killer = mk pkgs { };
        offline = mk pkgs { offline = true; };
      });

      apps = forAll (pkgs: {
        default = { type = "app"; program = "${self.packages.${pkgs.system}.default}/bin/video_killer"; };
        offline = { type = "app"; program = "${self.packages.${pkgs.system}.offline}/bin/video_killer_offline"; };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = [ pkgs.cargo pkgs.rustc pkgs.clippy pkgs.rustfmt pkgs.vlc ];
        };
      });
    };
}
