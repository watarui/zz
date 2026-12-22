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
      linux = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      # macOS（Apple シリコン）はパッケージだけ。開発は rustup で動かす（`./x`）ので、devShell は Linux だけにある
      darwin = [ "aarch64-darwin" ];
      forSystems =
        systems: f:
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

      # devShell の Rust: `rust-toolchain.toml` の版に、カバレッジを測るのに要る `llvm-tools` を足したもの。
      # **`rust-toolchain.toml` は触らない**（あのファイルは macOS の rustup も読むので、足すと手元の
      # toolchain に余分な部品を取らせることになる。カバレッジを測るのは devShell と CI の夜の仕事だけ）
      devToolchain = pkgs: (toolchain pkgs).override { extensions = [ "llvm-tools" ]; };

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

      # Linux のパッケージだけの分
      linuxPackage = pkgs: {
        nativeBuildInputs = with pkgs; [
          pkg-config
          makeWrapper
        ];
        buildInputs = buildLibs pkgs;
        # アプリの一覧に出すための .desktop とアイコン
        postInstall = ''
          install -Dm644 bundle/zz.desktop $out/share/applications/zz.desktop
          install -Dm644 bundle/zz.svg $out/share/icons/hicolor/scalable/apps/zz.svg
        '';
        postFixup = ''
          wrapProgram $out/bin/zz --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)}
        '';
      };

      # macOS のアイコン。絵は bundle/zz.svg だけを持ち、.icns はここで作る。大きさと形式は macOS の `iconutil` が
      # 作るものと同じ（16〜512 の 1 倍と 2 倍。16 と 32 の 1 倍は PNG でなく ARGB）
      icns =
        pkgs:
        pkgs.runCommand "zz.icns"
          {
            nativeBuildInputs = [
              pkgs.resvg
              pkgs.python3Packages.icnsutil
            ];
          }
          ''
            for size in 16 32 128 256 512; do
              resvg --width $size --height $size ${./bundle/zz.svg} icon_''${size}x$size.png
              resvg --width $((size * 2)) --height $((size * 2)) ${./bundle/zz.svg} icon_''${size}x$size@2x.png
            done
            for size in 16 32; do
              icnsutil convert icon_''${size}x$size.argb icon_''${size}x$size.png
              rm icon_''${size}x$size.png
            done
            icnsutil compose $out icon_*
          '';

      # macOS のパッケージだけの分: `Applications/zz.app` と、その中の zz を起動する `bin/zz`
      darwinPackage = pkgs: {
        nativeBuildInputs = with pkgs; [
          makeBinaryWrapper
          rcodesign
          removeReferencesTo
        ];
        # AppKit は、リンクした SDK の版で見た目と動きを変える。Xcode の新しい SDK で作った zz とそろえる。
        # Metal のシェーダーは gpui-kit が実行時にコンパイルするので、Xcode の `metal` は要らない
        buildInputs = [ pkgs.apple-sdk_26 ];
        # GPUI の macOS の crate（gpui_platform_apple）の build.rs は、隣のフォルダ `../gpui/src` からシェーダーの型を読む。
        # Nix が並べる依存のフォルダは名前に版が付く（`gpui-0.3.0`）ので、版のない名前で src だけを見せる
        # （Cargo.toml のないフォルダは、cargo が依存として読まない）
        postPatch = ''
          mkdir $cargoDepsCopy/gpui
          ln -s $cargoDepsCopy/gpui-[0-9]*/src $cargoDepsCopy/gpui/src
        '';
        # `bin/zz` は、シンボリックリンクでなく、.app の中の zz を起動する小さな実行ファイルにする。macOS では、リンク
        # 越しに起動した実行ファイルの場所はリンクの場所になり、アプリの識別子（Info.plist）が付かない
        postInstall = ''
          contents=$out/Applications/zz.app/Contents
          mkdir -p $contents/MacOS $contents/Resources
          mv $out/bin/zz $contents/MacOS/zz
          substitute bundle/Info.plist $contents/Info.plist --replace-fail __VERSION__ $version
          cp ${icns pkgs} $contents/Resources/zz.icns
          makeWrapper $contents/MacOS/zz $out/bin/zz
        '';
        # 実行ファイルに入った標準ライブラリのソースのパス（panic の位置）を消す。残すと、zz を入れた機械に Rust の
        # ツールチェーンまで入る。アドホック署名（公証はしない）は、実行ファイルを書き換え終えてから .app 全体へ付ける
        postFixup = ''
          remove-references-to -t ${toolchain pkgs} $out/Applications/zz.app/Contents/MacOS/zz
          rcodesign sign $out/Applications/zz.app
        '';
      };
    in
    {
      packages = forSystems (linux ++ darwin) (
        pkgs:
        let
          rustPlatform = pkgs.makeRustPlatform {
            cargo = toolchain pkgs;
            rustc = toolchain pkgs;
          };
        in
        {
          default = rustPlatform.buildRustPackage (
            {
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
              # テストは CI（devShell の中の cargo test）で動かす。パッケージを作るときにもう一度コンパイルしない
              doCheck = false;
            }
            // (if pkgs.stdenv.hostPlatform.isDarwin then darwinPackage pkgs else linuxPackage pkgs)
          );
        }
      );

      devShells = forSystems linux (pkgs: {
        default = pkgs.mkShell {
          packages = [
            (devToolchain pkgs)
            pkgs.pkg-config
            # テストがどの行を通っているかを測る（`cargo llvm-cov`。CI の夜の仕事と同じ道具）
            pkgs.cargo-llvm-cov
            # テストを流す（CI と同じ道具）。落ちたテストを数回だけやり直し、やり直しで通ったものを
            # `FLAKY` の行で教える = 揺れたテストを手で板に書かなくてよくなる
            pkgs.cargo-nextest
            # ミューテーションテスト（`cargo mutants`。CI の `quality.yml` も devShell の中でこれを使う）。
            # 直したテストが変異に気づくかを、1 つのファイルに絞って手元で確かめる
            pkgs.cargo-mutants
            # `quality.yml` がテストのメモリーに上限を掛ける `prlimit`
            pkgs.util-linux
            # zz が外界に出す口（`git`・`ps`）と、Linux の配布物（`cargo xtask dist` の `nix build`）。
            # 手元に何が入っているかに関わらず、devShell の中では同じものを使う
            pkgs.git
            pkgs.procps
            pkgs.nix
            # 差分テストの基準と、手で確かめるときの `nvim` を同じ 1 つにする（下の PATH の決まりと合わせて、
            # `$ZZ_NVIM_BIN` と `nvim` の版が食い違う余地をなくす）
            (nvim pkgs)
          ];
          buildInputs = buildLibs pkgs;
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
          # Neovim と比べる差分テスト（zz-core の against_nvim）が使う。zz の Vim は Neovim 0.13 を基準にする
          ZZ_NVIM_BIN = "${nvim pkgs}/bin/nvim";
          # シナリオ（`cargo xtask shot`）が使うフォントのフォルダ（`:` 区切り）。シナリオは、手元に入っているフォントで
          # なく、ここのフォントだけで描く（要素の場所と大きさはフォントで変わるので、どの機械でも同じ基準と比べられる
          # ように）。等幅と UI は Noto Sans CJK。DejaVu は、GPUI が最後に頼るフォントの一覧（`DejaVu Sans` など）に
          # 当たるものが 1 つもないと止まるので入れる
          ZZ_SCENE_FONTS = "${pkgs.noto-fonts-cjk-sans}/share/fonts:${pkgs.dejavu_fonts}/share/fonts";
          # **devShell は外の道具を一切拾わない**: PATH を devShell が足した分（`/nix/store` の下）だけにする。
          # 手元の `nvim`（0.12.7）を拾って、差分テストの基準（0.13.0）と版が食い違い、手で確かめた結果を
          # 読み違えたことがあった（2026-12-11）。要る道具は上の `packages` に足す（入れ忘れは、その道具を
          # 使う段がすぐ落ちるので分かる）
          shellHook = ''
            in_store=""
            IFS=':' read -ra dirs <<< "$PATH"
            for dir in "''${dirs[@]}"; do
              case "$dir" in
                /nix/store/*) in_store="''${in_store:+$in_store:}$dir" ;;
              esac
            done
            export PATH="$in_store"
          '';
        };
      });

      formatter = forSystems (linux ++ darwin) (pkgs: pkgs.nixfmt);
    };
}
