# localisation

## localisation ファイルを検索する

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

## ID から表示名を引く（--loc）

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
