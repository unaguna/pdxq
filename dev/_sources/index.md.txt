# pdxq

Hearts of Iron IV などの Paradox 社ゲームで使われるスクリプト形式（Clausewitz / PDX script）を扱う、jq 風のコマンドラインツールです。

```sh
# コスト 10 以上のフォーカスの ID
pdxq -r '..focus | select(.cost >= 10) | .id' common/national_focus/
```

- **MOD のファイルを直接検索できる**：重複キー、`date > 1939.1.1` のような演算子、エントリの順序をそのまま扱えます。
- **場所がわかる**：結果にファイル名と行番号を付けられます。
- **表示名を引ける**：フォーカスなどの ID から localisation のテキストを引けます。
- **JSON と相互に変換できる**：コメントや書式を保ったまま、[jq](https://jqlang.org/) で編集して書き戻せます。

## 目次

- [インストール](install.md)
- [チュートリアル](tutorial.md)：小さなファイルで、検索から書き換えまでを試します。
- [用途別のクエリ例](examples.md)：やりたいことから探せます。
- [クエリ言語](query.md)：書き方と関数の一覧です。
- [コマンドの使い方](cli.md)：オプション、終了コード、Windows での注意点です。
- [localisation](localisation.md)：`.yml` の検索と、ID から表示名を引く方法です。
- [JSON への変換](json.md)：jq での編集方法と、JSON の形式です。

```{toctree}
:hidden:

install
tutorial
examples
query
cli
localisation
json
```
