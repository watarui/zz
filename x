#!/usr/bin/env bash
# 開発のツールを、どの機械・どの worktree でも同じ版で動かす入口。
#
#   ./x cargo test
#   ./x cargo clippy --all-targets -- -D warnings
#   ./x            # Linux では devShell の対話シェルに入る
#
# Linux では flake の devShell（`nix develop`）の中で実行する。devShell は Rust の版を
# `rust-toolchain.toml` に合わせ、PATH を devShell が足したツールだけにする。
# macOS では Nix を使わず、rustup が `rust-toolchain.toml` を読んで版を合わせるので、そのまま実行する。
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

case "$(uname -s)" in
  Linux)
    if [ "$#" -eq 0 ]; then
      exec nix develop --option warn-dirty false "$root"
    fi
    exec nix develop --option warn-dirty false "$root" -c "$@"
    ;;
  Darwin)
    if [ "$#" -eq 0 ]; then
      echo "使い方: ./x <コマンド>…（例: ./x cargo test）" >&2
      exit 2
    fi
    exec "$@"
    ;;
  *)
    echo "./x: 対応していない OS です: $(uname -s)" >&2
    exit 1
    ;;
esac
