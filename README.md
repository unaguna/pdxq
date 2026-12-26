# pdxq

Hearts of Iron IV などの Paradox 社ゲームで使われるスクリプト形式（Clausewitz / PDX script）を扱う、jq 風のコマンドラインツールです。

HOI4 のファイルを **jq に似たクエリ言語で直接** 検索できます。重複キー、`date > 1939.1.1` のような演算子、エントリの順序をそのまま扱えます。PDX script ⇄ JSON の可逆変換器もあり、既存の [jq](https://jqlang.org/) で編集して書き戻すこともできます。

## 特長

- **HOI4 向けのクエリ言語**：`.focus` は重複キーのすべてを順に返します。`op` で演算子（`>` など）を、`line` で行番号を取り出せます。
- **可逆変換**：コメント・空行・インデント・CRLF・BOM・引用の有無を保持します。`--to-json` → `--from-json` で元のファイルとバイト単位で一致します（Kaiserreich の 5,381 ファイルで確認）。
- **編集してもコメントが残る**：パーサーは具象構文木（CST）を作るので、jq で値を書き換えても他の部分の書式とコメントはそのままです。
- 演算子 `=` `<` `>`（と `<=` `>=` `!=` `==` `?=`）、`@定数`、`rgb { }` / `hsv { }` などの型タグ、日付 `1936.1.1`、`var:5.owner` や `[IDEOLOGY]` のような値に対応します。
- 閉じていない `{`、余分な `}`、UTF-8 でないファイルも、内容を失わずに読み込み、警告を出します。UTF-8 でないファイルは Windows-1252 として読み、書き戻すときも Windows-1252 に戻します。

## インストール

Rust 1.88 以降が必要です。

```sh
cargo install --git https://github.com/unaguna/pdxq
```

## クエリ

```sh
pdxq [オプション] '<クエリ>' [ファイルまたはディレクトリ...]
pdxq [オプション] -f <クエリファイル> [ファイルまたはディレクトリ...]
```

```sh
# 全フォーカスの ID
pdxq -r '.focus_tree.focus.id' common/national_focus/

# 1939 年以降を条件にしている箇所（ファイル名と行番号付き）
pdxq --with-location '..date | select(op == ">" and . >= 1939.1.1)' events/

# コスト 10 以上のフォーカス
pdxq -r '..focus | select(.cost >= 10) | .id' common/national_focus/

# ID を指定してフォーカスを丸ごと表示（中のコメントも表示される）
pdxq '..focus | select(.id == "GER_army_reform")' common/national_focus/

# コストごとのフォーカス数
pdxq -r '[..focus.cost] | group_by(.) | map("\(.[0])\t\(length)") | .[]' common/national_focus/germany.txt

# 全ファイルをまとめて 1 回だけ実行する（-s）
pdxq -s -r '[.[] | ..focus.id] | length' common/national_focus/
```

ディレクトリを指定すると、`.txt` `.gui` `.gfx` `.mod` `.asset` と、localisation ファイル（名前が `l_english.yml` のように `l_<言語>.yml` で終わるもの）を再帰的に探します。ファイルごとにクエリを実行します。

### エントリが流れる

jq では JSON の値が流れますが、pdxq では **エントリ**（`key op value` の 1 文）が流れます。エントリは比較や計算では値として扱われ、`key` `op` `line` などの関数ではエントリそのものの情報を返します。

| 書き方 | 意味 |
| --- | --- |
| `.` | 入力（ファイルのときはファイル全体） |
| `.foo` / `."foo bar"` / `.35` | 子エントリのうちキーが `foo` のもの **すべて**（順序どおり） |
| `.foo[n]` | n 番目の `foo`（0 から。負数は後ろから） |
| `..` | 自分とすべての子孫 |
| `..foo` | 任意の深さの `foo`（`.. \| .foo?`） |
| `.[]` | ブロックの全エントリ（`{ GER ITA }` のようなキーのない値も） |
| `.[n]` / `.foo.[n]` | ブロックの n 番目のエントリ |
| `f?` | `f` のエラーを無視する |

キーがないときは何も返しません（エラーにはなりません）。`focus = X` のようなスカラーのエントリに `.id` を付けても同様です。そのため `..focus | .id` は `prerequisite = { focus = X }` を自然に読み飛ばします。キーの大文字と小文字は区別します。

### pdxq 独自の関数

| 関数 | 結果 |
| --- | --- |
| `key` | キー（キーのない値では `null`） |
| `op` | 演算子：`=` `>` `<` `>=` `<=` `!=` `==` `?=`、`foo { }` のように省略されていれば `""` |
| `value` | 値。ブロックの場合は、キーを付けずに表示される |
| `line` / `file` | 行番号とファイル名 |
| `quoted` | 値が `"` で囲まれていたか |
| `tag` | `rgb` `hsv` などの型タグ |
| `loc` | キーに対応する localisation のテキスト（`--loc` で読み込んだもの）。ないときは `null` |
| `version` | localisation の `KEY:0` の番号（文字列）。ないときは `null` |
| `parent` | 親のエントリ |
| `keys` / `has("k")` | ブロック内のキーの配列（重複を含む）／キーがあるか |
| `isblock` / `isscalar` | 値がブロックか／スカラーか |
| `count(f)` | `f` の結果の個数 |

### jq と同じもの

`|` `,` `( )` `[f]`、`select` `empty` `not` `and` `or` `//`、`==` `!=` `<` `<=` `>` `>=`、`+ - * / %`、`if ... then ... elif ... else ... end`、`f as $x | ...`、`reduce`、`try ... catch ...`、文字列の埋め込み `"\(.id): \(.cost)"`、`length` `type` `first` `last` `first(f)` `last(f)` `limit(n; f)` `nth(n; f)` `isempty(f)` `range` `map` `add` `any` `all` `sort` `sort_by` `group_by` `unique` `unique_by` `min` `max` `min_by` `max_by` `tostring` `tonumber` `ascii_downcase` `ascii_upcase` `startswith` `endswith` `contains` `ltrimstr` `rtrimstr` `split` `join` `test("正規表現"; "i")` `floor` `ceil` `round` `abs` `error` `values` `recurse` `true` `false` `null`。

関数定義（`def`）、オブジェクトの組み立て（`{a: 1}`）、書き換え（`=` `|=` `del` など）はまだ使えません。書き換えは次の段階で追加する予定です。

### 値と比較

- スカラーは書かれたとおりの文字列で保持します。比較と計算のときだけ解釈します。
- 両方が数値として読めれば数値として比較します（`1.000 == 1` は真、`-.15 < 0` は真）。
- 整数は桁数が多くても丸めずに比較し、`+` `-` `*` `/` `%` の結果も整数なら正確です（38 桁まで）。小数を含む計算は浮動小数点数で行います。
- 両方が日付（`1936.1.1`、`1939.1.1.12`）なら日付として比較します。
- 数値と、数値でない文字列（`@COST` など）の大小比較は常に偽です。`select(.cost >= 10)` は定数を使っているフォーカスを返しません。
- `yes` / `no` は `true` / `false` と等しいとみなします。ただし真偽の判定は jq と同じく `false` と `null` だけが偽で、`no` は真です。`select(.x == yes)` のように比べてください。
- クエリの中の文字列は `"GER"` のように引用符で囲みます。数値 `10`、日付 `1939.1.1`、`yes`、`no` はそのまま書けます。

### localisation ファイル

`.yml`（と `.yaml`）は localisation ファイルとして読みます。言語の見出し（`l_english:`）が 1 つのブロックになり、その中に各テキストが `キー = テキスト` のエントリとして並びます。そのため、ほかのファイルと同じクエリが使えます。

```sh
# キーを指定してテキストを表示する
pdxq -r '.l_english.GER_army_reform' localisation/english/

# テキストに "Kaiser" を含むエントリ（ファイル名と行番号付き）
pdxq --with-location '.l_english[] | select(test("Kaiser"))' localisation/

# 言語を問わずキーを探す
pdxq --with-location '..GER_army_reform' localisation/
```

- ゲームと同じく、`KEY:0 "text"` の番号は省略でき、字下げの有無や深さも問いません（YAML 風の `  KEY: "text"` も読めます）。番号は `version` で取り出せます。
- テキストは、最初の `"` から、そのあとに空白か `# コメント` しかない `"` までです。`"§Y"Expert"§!"` のように中の `"` がエスケープされていなくても読めます。
- クエリでは、テキストはゲームで表示される形になります。`\"` は `"` になり、`\n` などほかのエスケープは書かれたまま残ります。
- 結果のエントリは `KEY:0 "text"` の形で表示します。このとき中の `"` は `\"` と書きます。
- 標準入力は、最初の行（空行とコメントを除く）が `l_english:` のような見出しなら localisation として読みます。
- シングルクォート（`'text'`）や複数行のテキスト（`|` `>`）はゲームが読めないため、対応していません。
- `--to-json` と `--from-json` はまだ localisation に対応していません。

### ID から表示名を引く（--loc）

`--loc` で localisation を読み込んでおくと、クエリの中で `loc` を使って、ID などのキーからテキストを引けます。

```sh
# フォーカスの ID と表示名
pdxq --loc localisation/ -r '..focus | "\(.id)\t\(.id | loc)"' common/national_focus/

# ローカライズが抜けているフォーカス
pdxq --loc localisation/ -r '..focus.id | select(loc == null)' common/national_focus/

# テキストがどのファイルの何行目にあるか
pdxq --loc localisation/ --with-location '..focus.id | loc' common/national_focus/germany.txt
```

- `--loc` にはファイルかディレクトリを指定します。何回でも指定できます。ディレクトリからは、名前が `l_<言語>.yml` で終わるファイルを読みます。
- 読む言語は `--lang` で指定します（既定は `english`。`--lang japanese` なら `l_japanese:` の下を読む）。
- `loc` の結果は localisation のエントリです。`-r` ではテキストだけ、`--with-location` では場所付きで表示されます。
- 同じキーが何度も定義されているときは、`replace` という名前のフォルダーの中のファイルを先にし、あとはファイル名の順（`--loc` を複数指定したときは指定の順）で、最初の定義を使います。重複があったことは警告で知らせます。

### 出力

| オプション | 説明 |
| --- | --- |
| （既定） | PDX script で出力する。エントリは `id = GER_a`、ブロックは中のコメントも含めて字下げを直して出力。配列は `{ ... }` |
| `-r`, `--raw-output` | 文字列とスカラーのエントリを、キーと引用符なしの生のテキストで出力する |
| `-j`, `--json` | JSON（`--to-json` と同じ形式）で出力する。`-c` で 1 行に |
| `--with-location` | 結果の前に `ファイル:行: ` を付ける（`-j` では `line` と `path` を付ける） |
| `-e`, `--exit-status` | 最後の結果が `false` か `null`、または結果がないとき終了コード 1 |
| `-n`, `--null-input` | ファイルを読まず、`null` を入力にする |
| `-s`, `--slurp` | 全ファイルの配列を入力にして 1 回だけ実行する |
| `--arg 名前 値` | `$名前` に文字列を設定する |
| `--loc パス` | `loc` で使う localisation を読み込む（ファイルかディレクトリ。複数指定可） |
| `--lang 言語` | `--loc` で読む言語（既定は `english`） |
| `-f ファイル`, `--from-file ファイル` | クエリをファイルから読む。このとき位置引数はすべて入力ファイルになる |
| `-o ファイル`, `--output ファイル` | 標準出力の代わりにファイルへ書き出す（[詳細](#ファイルに書き出す-o)） |
| `-q`, `--quiet` | パーサーの警告を表示しない |

終了コードは jq に合わせています：クエリの構文エラーは 3、実行時エラーは 5、ファイルを読めない・解析できない・書き込めないときは 2（`--to-json` と `--from-json` でも同じ）。

実行時エラーには、原因になったエントリの場所を付けます。値がエントリでないときは、処理していた一番内側のエントリの場所です。

```text
$ pdxq '.f | .cost + 1' q.txt
pdxq: error (q.txt:12): cannot add string "@X" and number 1
```

### ファイルに書き出す（-o）

`-o` はクエリ、`--to-json`、`--from-json` のどれでも使えます。文字コードがシェルに変換されないので、PowerShell 5.1 でも元のバイト列のまま保存できます。

- すべて書き終えてからファイルを置き換えるので、入力と同じファイルも指定できます。
- `--from-json` でエラーがあったとき、またはエラーがあって出力が 1 つもなかったときは、既存のファイルをそのまま残します。

### クエリをファイルから読む（-f）

```sh
pdxq -r -f query.pdxq common/national_focus/
```

```
# query.pdxq：複数行と # コメントが書ける
..focus
| select(.id == "GER_army_reform")
| .cost
```

ファイルは UTF-8（BOM の有無は問いません）か、BOM 付きの UTF-16 で保存してください。

### Windows でクエリを渡すとき

PowerShell 5.1 は外部コマンドに渡す引数の中の `"` を消してしまい（PowerShell 7.3 で修正）、cmd.exe ではシングルクォートで囲めません。そのため `select(.id == "GER")` のような `"` を含むクエリは、そのままでは正しく渡りません。次のどちらかを使ってください。

- **`-f` でクエリをファイルから読む**：シェルの引用規則の影響を受けません。PowerShell 5.1 の `>` や `Out-File` で作ったファイル（UTF-16）も読めます。`Set-Content` を使うときは `-Encoding UTF8` を付けてください。
- **`--arg` で文字列を渡す**：クエリに `"` を書かずに済みます。

```powershell
# PowerShell（$ が展開されないようにシングルクォートで囲む）
pdxq --arg id GER '..focus | select(.id == $id)' common/national_focus/
```

```bat
rem cmd.exe
pdxq --arg id GER "..focus | select(.id == $id)" common/national_focus/
```

## JSON への変換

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

### PowerShell 5.1 で変換するとき

PowerShell 5.1 はパイプと `>` で文字コードを変換するため、日本語などが壊れることがあります。`-o` でファイルに書き出し、jq には `-a`（ASCII だけで出力）を付けてください。`>` で作られる UTF-16 の JSON も `--from-json` で読めます。

```powershell
pdxq --to-json f.txt -o f.json
jq -a -f edit.jq f.json > f2.json
pdxq --from-json f2.json -o f2.txt
```

`map/*.txt` の一部（CSV）は Clausewitz 形式ではないので対象外です。localisation ファイル（`.yml`）もまだ対象外です。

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
| `loc` | キーに対応する localisation のテキスト（`--loc` で読み込んだもの）。ないときは `null` |
| `version` | localisation の `KEY:0` の番号（文字列）。ないときは `null` |
| `trivia` | 既定と異なる空白・コメント（下記） |
| `unclosed` | ファイル末尾までに `}` で閉じられていなかった |
| `line` | 行番号（`--with-location` のとき） |

スカラーは型を推定せず、書かれたとおりの文字列で保持します（`1.000` と `1`、`yes` と `"yes"` を区別するため）。引用文字列の中のエスケープ（`\"` など）もそのままです。

### JSON から戻すとき

- `value` やキーに数値や真偽値を書いてもかまいません。`true` / `false` は `yes` / `no` になります。jq で計算した小数は `11.000000000000002` のようになることがあるので、必要なら丸めてください。
- 空白や `{` などを含む文字列は、`quoted` がなくても自動で引用符を付けます。
- `op` を省略すると `=` になります。
- `encoding` が `windows-1252` のドキュメントに Windows-1252 で表せない文字（`中` など）があると、そのドキュメントは出力せずエラーになります。UTF-8 で書くには `encoding` を `utf-8` にするか削除してください。古いバージョンが出力した `"encoding": "latin1"` も読め、元のバイトどおりに書き戻します。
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
  Kaiserreich-HOI4/history Kaiserreich-HOI4/interface Kaiserreich-HOI4/map Kaiserreich-HOI4/localisation
```

ファイル形式の調査結果は [調査ドキュメント](https://claude.ai/artifact/GCqy4WVutYMT1jQnTPxyo1) にあります。
