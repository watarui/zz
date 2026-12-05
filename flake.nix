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
            # 版は Cargo.toml だけに書く
            version = (pkgs.lib.importTOML ./Cargo.toml).package.version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            # 配布物を作る道具（xtask）は入れない
            cargoBuildFlags = [
              "--package"
              "zz"
            ];
            nativeBuildInputs = with pkgs; [
              pkg-config
              makeWrapper
            ];
            buildInputs = buildLibs pkgs;
            # テストは CI（devShell の中の cargo test）で動かす。パッケージを作るときにもう一度コンパイルしない
            doCheck = false;
            # アプリの一覧に出すための .desktop とアイコン
            postInstall = ''
              install -Dm644 bundle/zz.desktop $out/share/applications/zz.desktop
              install -Dm644 bundle/zz.svg $out/share/icons/hicolor/scalable/apps/zz.svg
            '';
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
          # 本物の Vim と比べる差分テスト（zz-core の against_vim）が使う。PATH の vim が Neovim の別名でも、これを使う
          ZZ_VIM_BIN = "${pkgs.vim}/bin/vim";
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
