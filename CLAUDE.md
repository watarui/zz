# CLAUDE.md

zz は Rust（edition 2024）と GPUI で作る、macOS / Linux 向けのテキストエディタ。

## ツールは `./x` を通して動かす

`cargo` などは、素のまま呼ばず `./x` の後ろに書く。Linux では flake の devShell（`nix develop`）の中で、
macOS では rustup の下でそのまま動き、どちらも `rust-toolchain.toml` の版になる。素の `cargo` は、
その機械に入っている別の版で動くことがある。

```sh
./x cargo fmt --check
./x cargo clippy --all-targets -- -D warnings
./x cargo test
./x cargo test -p zz ui_tests                 # 画面を出さない GUI のテスト
RUSTDOCFLAGS="-D warnings" ./x cargo doc --no-deps --document-private-items
nix build                                     # 配布するパッケージ（Linux と macOS。./x は要らない）
```

変えたら、少なくとも fmt・clippy・触った crate のテストを実行する。並行して作業しているときは
`cargo fmt` をワークスペース全体にかけず、触ったファイルだけ `./x rustfmt <ファイル>` にかける。

## main に入れるまで

main へは直接 push しない。手元で検証の台本（fmt・clippy・doc・触った crate のテスト）を実行し、最後の
`RESULT:` の行で判断する。通ったら、入れる台本が commit を main 以外のブランチに push し、CI と Scenes が
全部通るのを待って、同じ commit を main へ fast-forward で進める。台本の場所と使い方は、決まりの文書の「Git」の
節にある。

## 決まりの文書

開発の決まりは、git に入れない文書にある。各機械の本体のフォルダ（worktree の親）の `CLAUDE.local.md` から
読み込む。読み込まれていなければ、作業を始める前に利用者に場所を聞く。
