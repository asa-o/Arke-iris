<p align="center"><img src="../crates/app/assets/brand/arke.svg" width="96" alt="Iris のアイコン"></p>

<h1 align="center">Iris</h1>

<p align="center">Windows 用の高速なファイルエクスプローラー <a href="https://github.com/Koimsurai/Arke"><b>Arke</b></a> に、独自の機能を加えたフォークです。</p>

<p align="center"><sub>Iris is an unofficial, modified version of <a href="https://github.com/Koimsurai/Arke">Arke</a>, a file explorer for Windows.</sub></p>

> [!NOTE]
> **本家は [Koimsurai/Arke](https://github.com/Koimsurai/Arke) です。** Iris は 2026年12月から改変している非公式の版で、本家の作者が作成・サポートしているものではありません。
> Iris で起きた不具合や Iris への要望は、本家に報告しないでください。

高速な一覧表示や検索、タブ、2画面表示など、基本の機能はすべて本家のものです。使い方や性能は、[本家の README](https://github.com/Koimsurai/Arke#readme)([日本語](https://github.com/Koimsurai/Arke/blob/main/README.ja.md))をご覧ください。このページでは、Iris で追加した機能だけを紹介します。

## 独自の機能

| 機能 | できること |
| --- | --- |
| [Git 履歴](#git-履歴) | プレビュー欄で、ブランチの履歴と、コミットごとの変更ファイルを見る |
| [ピン留めしたタブをサイドバーに表示](#ピン留めしたタブをサイドバーに表示) | よく使うタブを、上部のタブから分けて置く |
| [「開く」「保存」ダイアログとの連動](#開く保存ダイアログとの連動) | 他のアプリのダイアログを、Iris で開いているフォルダーへ移動する |
| [本家の Arke との同時使用](#本家の-arke-との同時使用) | 設定などを分け、同じ PC で両方を使う |

### Git 履歴

![プレビュー欄に Git 履歴を表示し、1つのコミットの変更ファイルを開いた画面](assets/iris/git-history.png)

Git で管理しているフォルダーを開くと、プレビュー欄の上に「プレビュー」と「Git 履歴」の切り替えが出ます。

- 今のブランチの履歴を、分岐と統合の線、ブランチ名、タグ付きで表示します。
- コミットをクリックすると、変更されたファイルの一覧が下に開きます(**A** 追加、**M** 変更、**D** 削除、**R** 移動・名前の変更)。
- コミットにマウスを重ねると、メッセージの全文、日時、ID が出ます。
- 新しいコミットは自動で反映されます。
- リポジトリは読み取るだけで、変更しません。Git のインストールも不要です。

### ピン留めしたタブをサイドバーに表示

<img src="assets/iris/pinned-tabs.png" width="600" alt="サイドバーの下部に「ピン留めしたタブ」が並び、上部には残りのタブだけがある画面">

タブを上部に表示しているとき、ピン留めしたタブだけをサイドバーの下部に並べられます。

- 上部のタブをサイドバーの一覧へドラッグすると、ピン留めされます。上部へドラッグして戻すと、普通のタブに戻ります。
- 最初はオフです。**設定 › タブとウィンドウ › ピン留めしたタブをサイドバーに表示** でオンにします。

### 「開く」「保存」ダイアログとの連動

他のアプリの「開く」「保存」ダイアログを出したまま Iris で目的のフォルダーを開き、ダイアログに戻ると、そのフォルダーへ移動します。

| ダイアログを開いたとき | Iris で「天気アプリ」を開いて戻ったとき |
| --- | --- |
| ![「写真」フォルダーを表示しているダイアログ](assets/iris/dialog-before.png) | ![「天気アプリ」フォルダーへ移動したダイアログ](assets/iris/dialog-after.png) |

- 入力途中のファイル名は、そのまま残ります。
- 開いたばかりのダイアログは動かしません。Iris を使ってから戻ったときだけ移動します。
- 管理者として実行しているアプリと、独自のダイアログを使うアプリでは働きません。
- 最初からオンです。**設定 › 統合 › ファイルを開く・保存するダイアログを Iris のフォルダーへ移動** でオフにできます([仕組み](../docs/system-changes.md#other-apps-file-dialogs))。

### 本家の Arke との同時使用

Windows では、本家の Arke と Iris を同じ PC に入れて、同時に使えます。アイコンも変えてあるので、見分けがつきます。

| | 本家の Arke | Iris |
| --- | --- | --- |
| 実行ファイル | `arke.exe` | `iris.exe` |
| 設定 | `%APPDATA%\Arke` | `%APPDATA%\Iris` |
| 索引・ログ | `%LOCALAPPDATA%\Arke` | `%LOCALAPPDATA%\Iris` |
| 検索サービス | `ArkeIndex` | `IrisIndex` |
| 更新の確認先 | `Koimsurai/Arke` | `asa-o/Arke-iris` |

フォルダーをエクスプローラーの代わりに開く設定は、どちらか一方だけでオンにしてください。

## ビルド

配布用のファイルはまだないため、ソースからビルドします。Windows 10 か 11、MSVC のビルドツール、[rustup](https://rustup.rs/) が必要です。

```bash
git clone https://github.com/asa-o/Arke-iris.git
cd Arke-iris
cargo build --release --bin iris
```

できあがった `target\release\iris.exe` を実行します。

## ブランチの構成

本家の更新を取り込み続けられるように、機能ごとにブランチを分けています。

| ブランチ | 内容 |
| --- | --- |
| `main` | 本家の `main` と同じもの |
| `feature/*` | 独自の変更(1機能につき1ブランチ) |
| `build` | すべての `feature/*` を結合したもの(ビルドにはこれを使う) |

## ライセンス

本家と同じ [AGPL-3.0](../LICENSE) です。Copyright © 2026 Koimsurai([NOTICE](../NOTICE))。Iris での変更の内容と日付は、[コミットの履歴](https://github.com/asa-o/Arke-iris/commits/build)にあります。

「Arke」の名前とロゴの扱いは [TRADEMARK.md](../TRADEMARK.md)、第三者のライセンスは [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) にあります。
