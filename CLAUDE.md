# CLAUDE.md

zz は Rust（edition 2024）と GPUI で作る、macOS / Linux 向けのテキストエディタ。

## 道具は `./x` を通して動かす

`cargo` などは、素のまま呼ばず `./x` の後ろに書く。Linux では flake の devShell（`nix develop`）の中で、
macOS では rustup の下でそのまま動き、どちらも `rust-toolchain.toml` の版になる。素の `cargo` は、
その機械に入っている別の版で動くことがある。

```sh
./x cargo fmt --check
./x cargo clippy --all-targets -- -D warnings
./x cargo test
./x cargo test -p zz ui_tests                 # 画面を出さない GUI のテスト
./x cargo test -p zz-core i18n                # 対訳表の整合
RUSTDOCFLAGS="-D warnings" ./x cargo doc --no-deps --document-private-items
nix build                                     # Linux のパッケージ（./x は要らない）
```

変えたら、少なくとも fmt・clippy・触った crate のテストを実行する。並行して作業しているときは
`cargo fmt` をワークスペース全体にかけず、触ったファイルだけ `./x rustfmt <ファイル>` にかける。

## push の前の検証

push の前に、worktree を渡して検証の台本を実行し、最後の `RESULT:` の行で判断する。台本の場所と使い方は、
下で読み込む決まりの文書の「Git」の節にある。

## 決まりの文書

開発の決まりは、非公開の文書にある。その機械に置いてあれば、次の行で読み込まれる。

@~/w/zz-private/AGENTS.md
