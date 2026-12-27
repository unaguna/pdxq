# インストール

## ビルド済みのファイルを使う

[リリースページ](https://github.com/unaguna/pdxq/releases)から、お使いの環境のファイルをダウンロードして展開し、中の `pdxq`（Windows では `pdxq.exe`）を `PATH` の通ったフォルダーに置きます。

| 環境 | ファイル |
| --- | --- |
| Windows（x64） | `pdxq-x86_64-pc-windows-msvc.zip` |
| macOS（Apple シリコン） | `pdxq-aarch64-apple-darwin.tar.xz` |
| macOS（Intel） | `pdxq-x86_64-apple-darwin.tar.xz` |
| Linux（x64） | `pdxq-x86_64-unknown-linux-gnu.tar.xz` |
| Linux（ARM64） | `pdxq-aarch64-unknown-linux-gnu.tar.xz` |

## ソースからビルドする

Rust 1.88 以降が必要です。

```sh
cargo install --git https://github.com/unaguna/pdxq
```

## 確認する

バージョンが表示されれば、使える状態です。

```sh
pdxq --version
```

次は[チュートリアル](tutorial.md)に進んでください。
