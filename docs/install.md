# インストール

ビルド済みのファイルをダウンロードして置く方法をお勧めします。置いたファイル以外は何も変更しないので、アンインストールも簡単です。

## ダウンロードして置く（お勧め）

1. [リリースページ](https://github.com/unaguna/pdxq/releases/latest)から、お使いの環境のファイルをダウンロードします。

   | 環境 | ファイル |
   | --- | --- |
   | Windows（x64） | `pdxq-x86_64-pc-windows-msvc.zip` |
   | macOS（Apple シリコン） | `pdxq-aarch64-apple-darwin.tar.xz` |
   | macOS（Intel） | `pdxq-x86_64-apple-darwin.tar.xz` |
   | Linux（x64） | `pdxq-x86_64-unknown-linux-gnu.tar.xz` |
   | Linux（ARM64） | `pdxq-aarch64-unknown-linux-gnu.tar.xz` |

2. 展開して、中の `pdxq`（Windows では `pdxq.exe`）を `PATH` の通ったフォルダーに置きます。

3. ターミナルを開き、バージョンが表示されることを確かめます。

   ```sh
   pdxq --version
   ```

macOS で、開発元を確認できないという警告が出て実行できないときは、置いたファイルに対して次のコマンドを実行します。

```sh
xattr -d com.apple.quarantine /path/to/pdxq
```

更新するときは、新しいファイルで上書きします。アンインストールするときは、置いたファイルを削除します。

使えるようになったら、[チュートリアル](tutorial.md)に進んでください。

## その他の方法

### インストールスクリプトを使う

ダウンロードから `PATH` の設定までを、コマンド 1 つで済ませます。

Windows（PowerShell）：

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/unaguna/pdxq/releases/latest/download/pdxq-installer.ps1 | iex"
```

macOS、Linux：

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/unaguna/pdxq/releases/latest/download/pdxq-installer.sh | sh
```

ホームフォルダーの `.cargo/bin`（環境変数 `CARGO_HOME` があれば、その中の `bin`）に `pdxq` を置き、このフォルダーが `PATH` になければ追加します。`PATH` の追加には、Windows ではユーザー環境変数を、macOS と Linux では `.profile` や `.zshrc` などのシェルの設定ファイルを書き換えます。

アンインストール用のコマンドはありません。置かれた `pdxq` を削除してください。追加された `PATH` の設定は残ります。同じフォルダーは Rust のツールも使うので、設定を消すのは、ほかに使っているものがないときだけにしてください。

### cargo でインストールする

ソースからビルドします。Rust 1.88 以降が必要です。

```sh
cargo install --git https://github.com/unaguna/pdxq
```

アンインストールするときは、`cargo uninstall pdxq` を実行します。
