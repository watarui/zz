# zz

個人用のテキストエディタ（作業中）。

## コマンドライン

```sh
zz FILE...              # ファイルをタブで開く（前回のタブを戻したうえで）
zz FILE:LINE[:COL]      # その行（と列）にカーソルを置いて開く。コンパイラや grep の出力をそのまま渡せる
zz +LINE FILE           # 同じく、行だけ
zz --diff OLD NEW       # 2 つのファイルを比べた差分のタブを開く（差分だけを出す。前回のタブは戻さない）
zz --help | --version
```

- 行と列は 1 始まり。ファイルの外の行・列は端に丸める。
- `FILE:LINE` という名前のファイルが実際にあるなら、位置としては読まずに、そのファイルを開く。
- `--` のあとは、`-` で始まるものもすべてファイルの名前として読む。

### git の差分ビューアとして使う

```sh
git config --global difftool.zz.cmd 'zz --diff "$LOCAL" "$REMOTE"'
git config --global difftool.prompt false
git difftool --tool=zz            # いつも使うなら: git config --global diff.tool zz
```

`git difftool` はファイルごとに zz を起動し、そのウインドウを閉じると次のファイルへ進む。
`--diff` で開いたウインドウは前回のタブを戻さず、セッションも書き出さないので、ふつうに起動している zz の
タブとスクラッチパッドには影響しない。
