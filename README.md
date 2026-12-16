# pdxq

Hearts of Iron IV などの Paradox 社ゲームで使われるスクリプト形式（Clausewitz / PDX script）を扱う、jq 風のコマンドラインツールです。

現在は第 1 段階として **PDX script ⇄ JSON の変換器** を提供します。JSON に変換して既存の [jq](https://jqlang.org/) で検索・編集し、PDX script に書き戻せます。独自のクエリ言語は、同じパーサーの上に今後追加する予定です。

## 特長

- **可逆変換**：コメント・空行・インデント・CRLF・BOM・引用の有無を保持します。`--to-json` → `--from-json` で元のファイルとバイト単位で一致します（Kaiserreich の 5,381 ファイルで確認）。
- **編集してもコメントが残る**：パーサーは具象構文木（CST）を作るので、jq で値を書き換えても他の部分の書式とコメントはそのままです。
- **重複キーと順序**：`focus = {...}` の繰り返しなど、同じキーの出現をすべて順序どおりに保持します。
- 演算子 `=` `<` `>`（と `<=` `>=` `!=` `==` `?=`）、`@定数`、`rgb { }` / `hsv { }` などの型タグ、日付 `1936.1.1`、`var:5.owner` や `[IDEOLOGY]` のような値に対応します。
- 閉じていない `{`、余分な `}`、UTF-8 でないファイルも、内容を失わずに読み込み、警告を出します。

## インストール

```sh
cargo install --git https://github.com/unaguna/pdxq
```

## 使い方

```sh
# JSON に変換（ファイル・ディレクトリ・標準入力）
pdxq --to-json common/national_focus/germany.txt
pdxq --to-json -c common/national_focus | jq ...

# 全フォーカスの ID を列挙
pdxq --to-json -c common/national_focus \
  | jq -r '.entries[] | select(.key=="focus_tree") | .value[] | select(.key=="focus") | .value[] | select(.key=="id") | .value'

# 1939 年以降を条件にしている箇所を、ファイル名と行番号付きで探す
pdxq --to-json -c --with-location events \
  | jq -r '.path as $p | .. | objects | select(.key=="date" and .op==">") | "\($p):\(.line): date > \(.value)"'

# コストを 2 倍にして別ファイルに書き出す（コメントや書式は保持される）
pdxq --to-json f.txt | jq '(.. | objects | select(.key=="cost") | .value) |= (tonumber * 2)' | pdxq --from-json > f2.txt

# ディレクトリ内のファイルをまとめて編集し、元のファイルに書き戻す
pdxq --to-json -c common/ideas | jq -c '...' | pdxq --from-json --write
```

| オプション | 説明 |
| --- | --- |
| `--to-json` | PDX script を JSON に変換する。ファイルごとに 1 つの JSON を出力する |
| `--from-json` | JSON（複数可）を PDX script に戻す |
| `-c`, `--compact` | JSON を 1 行で出力する |
| `--no-trivia` | コメントと書式を出力しない。戻すと既定の書式（整形済み）になる |
| `--with-location` | 各エントリに行番号 `line` を付ける |
| `-w`, `--write` | `--from-json` で、各 JSON の `path` のファイルに書き込む |
| `-q`, `--quiet` | 警告を表示しない |

ディレクトリを指定すると、`.txt` `.gui` `.gfx` `.mod` `.asset` を再帰的に探します。`map/*.txt` の一部（CSV）や `localisation/*.yml` は Clausewitz 形式ではないので対象外です。

## JSON の形式

ファイルは次のオブジェクトになります。

```json
{
  "path": "common/national_focus/germany.txt",
  "newline": "\r\n",
  "indent": "\t",
  "entries": [ ... ]
}
```

ブロックは、文を順序どおりに並べた **エントリの配列** です。JSON のオブジェクトにすると重複キーと順序が失われるためです。

```text
date > 1939.1.1          →  {"key": "date", "op": ">", "value": "1939.1.1"}
name = "Kaiserreich"     →  {"key": "name", "op": "=", "value": "Kaiserreich", "quoted": true}
focus = { id = a }       →  {"key": "focus", "op": "=", "value": [{"key": "id", "op": "=", "value": "a"}]}
countries = { GER ITA }  →  {"key": "countries", "op": "=", "value": [{"value": "GER"}, {"value": "ITA"}]}
color = rgb { 1 2 3 }    →  {"key": "color", "op": "=", "value": [{"value": "1"}, ...], "tag": "rgb"}
foo { a }                →  {"key": "foo", "op": "", "value": [...]}
```

| フィールド | 内容 |
| --- | --- |
| `key` | キー。キーのない値（配列の要素）にはない |
| `op` | 演算子。`=` `<` `>` など。`foo { }` のように省略されているときは `""` |
| `value` | 値。スカラーは文字列、ブロックはエントリの配列 |
| `quoted` / `key_quoted` | 値／キーが `"` で囲まれていた |
| `tag` | `rgb` `hsv` などの型タグ |
| `trivia` | 既定と異なる空白・コメント（下記） |
| `unclosed` | ファイル末尾までに `}` で閉じられていなかった |
| `line` | 行番号（`--with-location` のとき） |

スカラーは型を推定せず、書かれたとおりの文字列で保持します（`1.000` と `1`、`yes` と `"yes"` を区別するため）。引用文字列の中のエスケープ（`\"` など）もそのままです。

### JSON から戻すとき

- `value` やキーに数値や真偽値を書いてもかまいません。`true` / `false` は `yes` / `no` になります。jq で計算した小数は `11.000000000000002` のようになることがあるので、必要なら丸めてください。
- 空白や `{` などを含む文字列は、`quoted` がなくても自動で引用符を付けます。
- `op` を省略すると `=` になります。
- 知らないフィールドがあるとエラーになります（`vaule` のような書き間違いを見つけるため）。`path` と `line` は無視されます。

### trivia（コメントと書式）

`trivia` には、エントリの前後にある空白とコメントを元のテキストのまま入れます。既定の書式（改行＋インデント、` = ` の前後の空白 1 つ、など）と同じ部分は省略されるので、きれいに整形されたファイルでは `trivia` はほとんど出ません。

| キー | 位置 |
| --- | --- |
| `before` | エントリの前（直前の行のコメントを含む） |
| `after_key` / `after_op` | キーと演算子の間／演算子と値の間 |
| `after_tag` | `rgb` と `{` の間 |
| `close` | 閉じ `}` の前 |
| `after` | 同じ行の末尾コメント（`a = b # ここ`） |

ファイル末尾の空白とコメントは、ドキュメントの `end` に入ります。新しく追加したエントリなど `trivia` がない部分は、深さに応じた既定の書式で出力されます。

## 開発

```sh
cargo test

# 実際の MOD で可逆性を確かめる
git clone --depth 1 https://github.com/Kaiserreich/Kaiserreich-HOI4.git
cargo run --release --example roundtrip -- Kaiserreich-HOI4/common Kaiserreich-HOI4/events \
  Kaiserreich-HOI4/history Kaiserreich-HOI4/interface Kaiserreich-HOI4/map
```

ファイル形式の調査結果は [調査ドキュメント](https://claude.ai/artifact/GCqy4WVutYMT1jQnTPxyo1) にあります。
