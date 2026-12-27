# JSON への変換

```sh
# JSON に変換（ファイル・ディレクトリ・標準入力）
pdxq --to-json common/national_focus/germany.txt
pdxq --to-json -c common/national_focus | jq ...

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
| `--dry-run` | `--write` で書き込まずに、内容が変わるファイルの一覧を出力する |
| `-o`, `--output` | 標準出力の代わりにファイルへ書き出す |
| `-q`, `--quiet` | 警告を表示しない |

`--write` は、すべての JSON を確かめてから書き込みます。1 つでもエラーがあれば、どのファイルも変更しません。内容が変わらないファイルには触れません。書き込み先は `path` のとおりで、作業ディレクトリの外にも書き込みます。信頼できない JSON を使うときは、先に `--dry-run` で確かめてください。

`map/*.txt` の一部（CSV）は Clausewitz 形式ではないので対象外です。localisation ファイル（`.yml`）もまだ対象外です。

## PowerShell 5.1 で変換するとき

PowerShell 5.1 はパイプと `>` で文字コードを変換するため、日本語などが壊れることがあります。`-o` でファイルに書き出し、jq には `-a`（ASCII だけで出力）を付けてください。`>` で作られる UTF-16 の JSON も `--from-json` で読めます。

```powershell
pdxq --to-json f.txt -o f.json
jq -a -f edit.jq f.json > f2.json
pdxq --from-json f2.json -o f2.txt
```

## JSON の形式

ファイルは次のオブジェクトになります。

```text
{
  "path": "common/national_focus/germany.txt",
  "newline": "\r\n",
  "indent": "\t",
  "entries": [ ... ]
}
```

UTF-8 でないファイルには `"encoding": "windows-1252"`、BOM 付きのファイルには `"bom": true` が付きます。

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
| `version` | localisation の `KEY:0` の番号（文字列）。ないときは `null` |
| `trivia` | 既定と異なる空白・コメント（下記） |
| `unclosed` | ファイル末尾までに `}` で閉じられていなかった |
| `line` | 行番号（`--with-location` のとき） |

スカラーは型を推定せず、書かれたとおりの文字列で保持します（`1.000` と `1`、`yes` と `"yes"` を区別するため）。引用文字列の中のエスケープ（`\"` など）もそのままです。

## JSON から戻すとき

- `value` やキーに数値や真偽値を書いてもかまいません。`true` / `false` は `yes` / `no` になります。jq で計算した小数は `11.000000000000002` のようになることがあるので、必要なら丸めてください。
- 空白や `{` などを含む文字列は、`quoted` がなくても自動で引用符を付けます。
- `op` を省略すると `=` になります。
- `encoding` が `windows-1252` のドキュメントに Windows-1252 で表せない文字（`中` など）があると、そのドキュメントは出力せずエラーになります。UTF-8 で書くには `encoding` を `utf-8` にするか削除してください。古いバージョンが出力した `"encoding": "latin1"` も読め、元のバイトどおりに書き戻します。
- 知らないフィールドがあるとエラーになります（`vaule` のような書き間違いを見つけるため）。`path` と `line` は無視されます。

## trivia（コメントと書式）

`trivia` には、エントリの前後にある空白とコメントを元のテキストのまま入れます。既定の書式（改行＋インデント、` = ` の前後の空白 1 つ、など）と同じ部分は省略されるので、きれいに整形されたファイルでは `trivia` はほとんど出ません。

| キー | 位置 |
| --- | --- |
| `before` | エントリの前（直前の行のコメントを含む） |
| `after_key` / `after_op` | キーと演算子の間／演算子と値の間 |
| `after_tag` | `rgb` と `{` の間 |
| `close` | 閉じ `}` の前 |
| `after` | 同じ行の末尾コメント（`a = b # ここ`） |

ファイル末尾の空白とコメントは、ドキュメントの `end` に入ります。新しく追加したエントリなど `trivia` がない部分は、深さに応じた既定の書式で出力されます。
