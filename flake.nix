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
            # 画面のない動作確認（`cargo xtask shot`）: 画面のない Wayland のコンポジタと、スクリーンショット。
            # キーとマウスは xtask が仮想のキーボード・マウスとして送る。配布物（packages.default）には入れない
            # sway の包み（pkgs.sway）は D-Bus がないと dbus-run-session を挟んで失敗するので、包まないものを使う
            pkgs.sway-unwrapped
            pkgs.grim
          ];
          buildInputs = buildLibs pkgs;
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
          # Neovim と比べる差分テスト（zz-core の against_nvim）が使う。zz の Vim は Neovim を基準にする
          ZZ_NVIM_BIN = "${pkgs.neovim-unwrapped}/bin/nvim";
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
