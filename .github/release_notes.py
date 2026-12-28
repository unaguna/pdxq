"""Rewrite the installation part of a release's notes.

    python .github/release_notes.py TAG < OLD_NOTES > NEW_NOTES

dist writes the notes with the install scripts first.  This puts the archives
first, in the same order as docs/install.md.  Text above the installation part
(a changelog) is kept.  Running it again on its own output changes nothing.
"""

import re
import sys

RELEASES = "https://github.com/unaguna/pdxq/releases/download"
DOCS = "https://unaguna.github.io/pdxq"

ARCHIVES = [
    ("Windows（x64）", "pdxq-x86_64-pc-windows-msvc.zip"),
    ("macOS（Apple シリコン）", "pdxq-aarch64-apple-darwin.tar.xz"),
    ("macOS（Intel）", "pdxq-x86_64-apple-darwin.tar.xz"),
    ("Linux（x64）", "pdxq-x86_64-unknown-linux-gnu.tar.xz"),
    ("Linux（ARM64）", "pdxq-aarch64-unknown-linux-gnu.tar.xz"),
]

# The first heading of the installation part, from dist or from this script.
START = re.compile(r"^## (?:Install pdxq |Download pdxq |インストール$)", re.MULTILINE)


def install_notes(tag):
    base = f"{RELEASES}/{tag}"
    rows = "\n".join(
        f"| {platform} | [{name}]({base}/{name}) | [SHA-256]({base}/{name}.sha256) |"
        for platform, name in ARCHIVES
    )
    return f"""## インストール

お使いの環境のファイルをダウンロードして展開し、中の `pdxq`（Windows では `pdxq.exe`）を `PATH` の通ったフォルダーに置きます。アンインストールするときは、そのファイルを削除します。

| 環境 | ファイル | チェックサム |
| --- | --- | --- |
{rows}

### その他の方法

インストールスクリプトを使う（Windows の PowerShell）：

```powershell
powershell -ExecutionPolicy Bypass -c "irm {base}/pdxq-installer.ps1 | iex"
```

インストールスクリプトを使う（macOS、Linux）：

```sh
curl --proto '=https' --tlsv1.2 -LsSf {base}/pdxq-installer.sh | sh
```

cargo でインストールする（Rust が必要です）：

```sh
cargo install --git https://github.com/unaguna/pdxq --tag {tag}
```

それぞれの方法の詳しい説明は、[ドキュメント]({DOCS}/)の「インストール」にあります。
"""


def rewrite(notes, tag):
    notes = notes.replace("\r\n", "\n")
    start = START.search(notes)
    if start is None:
        sys.exit("release_notes.py: the installation part was not found")
    return notes[: start.start()] + install_notes(tag)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.stdin.reconfigure(encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stdout.write(rewrite(sys.stdin.read(), sys.argv[1]))
