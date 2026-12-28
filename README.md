# pdxq

Hearts of Iron IV などの Paradox 社ゲームで使われるスクリプト形式（Clausewitz / PDX script）を扱う、jq 風のコマンドラインツールです。

HOI4 のファイルを **jq に似たクエリ言語で直接** 検索できます。重複キー、`date > 1939.1.1` のような演算子、エントリの順序をそのまま扱えます。PDX script ⇄ JSON の可逆変換器もあり、既存の [jq](https://jqlang.org/) で編集して書き戻すこともできます。

**ドキュメント：<https://unaguna.github.io/pdxq/>**

## 特長

- **HOI4 向けのクエリ言語**：`.focus` は重複キーのすべてを順に返します。`op` で演算子（`>` など）を、`line` で行番号を取り出せます。
- **可逆変換**：コメント・空行・インデント・CRLF・BOM・引用の有無を保持します。`--to-json` → `--from-json` で元のファイルとバイト単位で一致します（Kaiserreich の 5,381 ファイルで確認）。
- **編集してもコメントが残る**：パーサーは具象構文木（CST）を作るので、jq で値を書き換えても他の部分の書式とコメントはそのままです。
- 演算子 `=` `<` `>`（と `<=` `>=` `!=` `==` `?=`）、`@定数`、`rgb { }` / `hsv { }` などの型タグ、日付 `1936.1.1`、`var:5.owner` や `[IDEOLOGY]` のような値に対応します。
- 閉じていない `{`、余分な `}`、UTF-8 でないファイルも、内容を失わずに読み込み、警告を出します。UTF-8 でないファイルは Windows-1252 として読み、書き戻すときも Windows-1252 に戻します。

## インストール

[リリースページ](https://github.com/unaguna/pdxq/releases/latest)から、お使いの環境のファイル（Windows は `.zip`、macOS と Linux は `.tar.xz`）をダウンロードして展開し、中の `pdxq`（Windows では `pdxq.exe`）を `PATH` の通ったフォルダーに置きます。アンインストールするときは、そのファイルを削除します。

環境ごとのファイル名と、その他の方法（インストールスクリプト、`cargo install`）は、[インストール](docs/install.md)を見てください。

## 使い方

```sh
# 全フォーカスの ID
pdxq -r '.focus_tree.focus.id' common/national_focus/

# 1939 年以降を条件にしている箇所（ファイル名と行番号付き）
pdxq --with-location '..date | select(op == ">" and . >= 1939.1.1)' events/

# フォーカスの ID と表示名
pdxq --loc localisation/ -r '..focus | "\(.id)\t\(.id | loc)"' common/national_focus/

# JSON に変換し、jq で編集して書き戻す
pdxq --to-json -c common/ideas | jq -c '...' | pdxq --from-json --write
```

## ドキュメント

[公開サイト](https://unaguna.github.io/pdxq/)では、検索とバージョンの切り替えができます。このリポジトリの中でも読めます。

- [インストール](docs/install.md)
- [チュートリアル](docs/tutorial.md)
- [用途別のクエリ例](docs/examples.md)
- [クエリ言語](docs/query.md)
- [コマンドの使い方](docs/cli.md)（オプション、終了コード、Windows での注意点）
- [localisation](docs/localisation.md)
- [JSON への変換](docs/json.md)

## 開発

```sh
cargo test

# 実際の MOD で可逆性を確かめる
git clone --depth 1 https://github.com/Kaiserreich/Kaiserreich-HOI4.git
cargo run --release --example roundtrip -- Kaiserreich-HOI4/common Kaiserreich-HOI4/events \
  Kaiserreich-HOI4/history Kaiserreich-HOI4/interface Kaiserreich-HOI4/map Kaiserreich-HOI4/localisation
```

ファイル形式の調査結果は [調査ドキュメント](https://claude.ai/artifact/GCqy4WVutYMT1jQnTPxyo1) にあります。

### ドキュメント

`docs/` を [Sphinx](https://www.sphinx-doc.org/) でビルドします（Python 3.13 以降）。

```sh
pip install -r docs/requirements.txt
sphinx-build -W docs docs/_build/html
python -m http.server -d docs/_build/html
```

公開用のファイルは、GitHub Actions が `gh-pages` ブランチにバージョンごとのフォルダーで追加します。`v0.2.0` のようなタグはそのバージョンと `stable`、`develop` ブランチは `dev` になります。公開済みのほかのバージョンはビルドし直しません。
