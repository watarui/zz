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
      # Neovim と比べる差分テストの基準（公式の配布物。nixpkgs が 0.13 になったら pkgs.neovim-unwrapped に戻す）
      nvim =
        pkgs:
        let
          asset =
            {
              x86_64-linux = {
                name = "nvim-linux-x86_64";
                hash = "sha256-xXKfcvThkotamGI39rngdRRxckc0OJw9YRDauFeoBaA=";
              };
              aarch64-linux = {
                name = "nvim-linux-arm64";
                hash = "sha256-K3AI9/fb95S12emiFCLWKbTkbfmJVLZ+yh4HAMIfmLg=";
              };
            }
            .${pkgs.stdenv.hostPlatform.system};
        in
        pkgs.stdenv.mkDerivation {
          pname = "neovim-bin";
          version = "0.13.0";
          src = pkgs.fetchurl {
            url = "https://github.com/neovim/neovim/releases/download/v0.13.0/${asset.name}.tar.gz";
            inherit (asset) hash;
          };
          nativeBuildInputs = [ pkgs.autoPatchelfHook ];
          buildInputs = [ pkgs.stdenv.cc.cc.lib ];
          dontConfigure = true;
          dontBuild = true;
          # 実行ファイルは自分の場所から ../share の runtime（`gc` などの Lua の割り当て）を探す
          installPhase = ''
            mkdir -p $out
            cp -r bin lib share $out/
          '';
        };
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
          # Neovim と比べる差分テスト（zz-core の against_nvim）が使う。zz の Vim は Neovim 0.13 を基準にする
          ZZ_NVIM_BIN = "${nvim pkgs}/bin/nvim";
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
