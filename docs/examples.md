# 用途別のクエリ例

MOD のフォルダーで実行する例です。ディレクトリを指定すると、中のファイルを再帰的に探し、ファイルごとにクエリを実行します。

## フォーカスを調べる

```sh
# 全フォーカスの ID
pdxq -r '.focus_tree.focus.id' common/national_focus/

# コスト 10 以上のフォーカス
pdxq -r '..focus | select(.cost >= 10) | .id' common/national_focus/

# ID を指定してフォーカスを丸ごと表示（中のコメントも表示される）
pdxq '..focus | select(.id == "GER_army_reform")' common/national_focus/

# 特定のフォーカスを前提条件にしているフォーカス
pdxq -r '..focus | select(.prerequisite.focus == "GER_army_reform") | .id' common/national_focus/
```

## 使われている場所を探す

```sh
# 1939 年以降を条件にしている箇所（ファイル名と行番号付き）
pdxq --with-location '..date | select(op == ">" and . >= 1939.1.1)' events/

# cost が書かれている箇所
pdxq --with-location '..cost' common/national_focus/

# 画像の定義（spriteType と SpriteType の表記の違いを区別しない）
pdxq --with-location --ignore-case '..spriteType.name' interface/
```

## 集計する

```sh
# コストごとのフォーカス数
pdxq -r '[..focus.cost] | group_by(.) | map("\(.[0])\t\(length)") | .[]' common/national_focus/germany.txt

# 1 つのファイルのコストの合計
pdxq -r '[..focus.cost] | add' common/national_focus/germany.txt

# 全ファイルを合わせたフォーカス数（-s は全ファイルをまとめて 1 回だけ実行する）
pdxq -s -r '[.[] | ..focus.id] | length' common/national_focus/
```

## 表や JSON に書き出す

```sh
# フォーカスの ID・座標・コストの CSV（Excel などで開ける。項目がなければ空欄）
pdxq -r '..focus | {id, x, y, cost} | @csv' common/national_focus/germany.txt -o focus.csv

# 表示名も付けたタブ区切りの表
pdxq --loc localisation/ -r '..focus | {id, name: .id | loc} | @tsv' common/national_focus/

# 必要な項目だけの JSON（1 行に 1 件）
pdxq -j -c '..focus | {id, cost}' common/national_focus/
```

`{ }` と `@csv` の詳しい説明は[クエリ言語](query.md#オブジェクトを組み立てる)にあります。

## 間違いを見つける

```sh
# 複数のファイルにまたがって重複しているフォーカスの ID
pdxq -s -r '[.[] | ..focus.id] | group_by(.) | map(select(length > 1) | .[0]) | .[]' common/national_focus/

# ローカライズが抜けているフォーカス
pdxq --loc localisation/ -r '..focus.id | select(loc == null)' common/national_focus/
```

## 表示名を使う

```sh
# フォーカスの ID と表示名
pdxq --loc localisation/ -r '..focus | "\(.id)\t\(.id | loc)"' common/national_focus/

# テキストに "Kaiser" を含む localisation
pdxq --with-location '.l_english[] | select(test("Kaiser"))' localisation/
```

詳しくは [localisation](localisation.md) を参照してください。

## まとめて書き換える

```sh
# 内容が変わるファイルを確かめる
pdxq --to-json -c common/national_focus | jq -c '(.. | objects | select(.key=="cost") | .value) |= (tonumber * 2)' | pdxq --from-json --write --dry-run

# 元のファイルに書き戻す
pdxq --to-json -c common/national_focus | jq -c '(.. | objects | select(.key=="cost") | .value) |= (tonumber * 2)' | pdxq --from-json --write
```

この例は、`cost` の値がすべて数値であることを前提にしています。`@定数` があると `tonumber` がエラーになります。詳しくは [JSON への変換](json.md)を参照してください。
