# チュートリアル

小さなフォーカスツリーを使って、検索から書き換えまでを順に試します。先に[インストール](install.md)を済ませてください。

コマンドは Linux、macOS、PowerShell 7.3 以降を想定しています。それより古い PowerShell や cmd.exe では、[`"` を含むクエリの渡し方](cli.md#windows-でクエリを渡すとき)が異なります。

## ファイルを用意する

次の内容を `sample.txt` という名前で保存します。

```text
focus_tree = {
    id = sample_focus

    focus = {
        id = GER_army_reform
        cost = 10
        x = 0
        y = 0
        available = {
            date > 1939.1.1 # 開戦の年から
        }
    }

    focus = {
        id = GER_navy
        cost = 5
        prerequisite = { focus = GER_army_reform }
    }

    focus = {
        id = GER_air_force
        cost = 5
        prerequisite = { focus = GER_army_reform }
    }
}
```

## キーをたどる

`.` に続けてキーを書くと、その値を取り出せます。

```console
$ pdxq '.focus_tree.focus.id' sample.txt
id = GER_army_reform
id = GER_navy
id = GER_air_force
```

`focus` は 3 回出てきますが、pdxq は同じキーの **すべて** を順に返します。

`-r` を付けると、値だけを出力します。

```console
$ pdxq -r '.focus_tree.focus.id' sample.txt
GER_army_reform
GER_navy
GER_air_force
```

## 条件で絞り込む

`..focus` は、どの深さにある `focus` でも見つけます。`select( )` で条件に合うものだけを残し、`|` で次の処理に渡します。

```console
$ pdxq -r '..focus | select(.cost >= 10) | .id' sample.txt
GER_army_reform
```

最後の `.id` を外すと、フォーカスを丸ごと表示します。中のコメントも残ります。

```console
$ pdxq '..focus | select(.id == "GER_army_reform")' sample.txt
focus = {
    id = GER_army_reform
    cost = 10
    x = 0
    y = 0
    available = {
        date > 1939.1.1 # 開戦の年から
    }
}
```

## 演算子と行番号を調べる

`op` で演算子を取り出せます。`--with-location` を付けると、結果の前にファイル名と行番号が付きます。

```console
$ pdxq --with-location '..date | select(op == ">")' sample.txt
sample.txt:10: date > 1939.1.1
```

## 一覧にする

文字列の中に `\(...)` と書くと、クエリの結果を埋め込めます。`\t` はタブです。

```console
$ pdxq -r '..focus | "\(.id)\t\(.cost)"' sample.txt
GER_army_reform	10
GER_navy	5
GER_air_force	5
```

## 値を書き換える

クエリでの書き換えにはまだ対応していないので、JSON に変換して [jq](https://jqlang.org/) で編集し、元の形式に戻します。次の例は、すべてのコストを 2 倍にして `new.txt` に書き出します。

```sh
pdxq --to-json sample.txt | jq '(.. | objects | select(.key=="cost") | .value) |= (tonumber * 2)' | pdxq --from-json -o new.txt
```

変わるのは `cost` の値だけです。コメントと書式はそのまま残ります。

```console
$ pdxq -r '..focus | "\(.id)\t\(.cost)"' new.txt
GER_army_reform	20
GER_navy	10
GER_air_force	10
```

## 次に読むもの

- [用途別のクエリ例](examples.md)
- [クエリ言語](query.md)
- [JSON への変換](json.md)
