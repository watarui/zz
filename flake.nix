{
  description = "zz: GPUI で作る軽量テキストエディタ";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    # nixpkgs の rustc は GPUI が使う機能に追いつかないことがあるので、rust-toolchain.toml の版を使う
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );

      toolchain = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;

      # ビルド時にリンクするもの（フォント・キー配列・Wayland / X11）
      buildLibs =
        pkgs: with pkgs; [
          fontconfig
          freetype
          libxkbcommon
          wayland
          libxcb
          libx11
        ];
      # 実行時に dlopen で読むもの（GPU は Vulkan で描く）
      runtimeLibs =
        pkgs: with pkgs; [
          vulkan-loader
          wayland
          libxkbcommon
          libxcb
          libx11
          fontconfig
          freetype
        ];
    in
    {
      packages = forAll (
        pkgs:
        let
          rustPlatform = pkgs.makeRustPlatform {
            cargo = toolchain pkgs;
            rustc = toolchain pkgs;
          };
        in
        {
          default = rustPlatform.buildRustPackage {
            pname = "zz";
            version = "0.1.0";
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = with pkgs; [
              pkg-config
              makeWrapper
            ];
            buildInputs = buildLibs pkgs;
            postFixup = ''
              wrapProgram $out/bin/zz --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)}
            '';
          };
        }
      );

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = [
            (toolchain pkgs)
            pkgs.pkg-config
          ];
          buildInputs = buildLibs pkgs;
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
