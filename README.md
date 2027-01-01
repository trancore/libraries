# Libraries

※ このアプリはバイブコーディングによって作成されています。

Libraries は、選んだフォルダとその配下のファイルをプレビューしながら検索する、macOS と Windows 用のデスクトップアプリです。OS で開ける NAS の共有フォルダや外付けドライブも選択できます。

## 使い方

1. 「フォルダを選択」で検索対象を選びます。最後に選んだフォルダは次回も開きます。
2. 一覧のフォルダをダブルクリックするか、選んで Enter キーを押すと、その中を表示します。上のフォルダ名をクリックして上位に戻ると、検索語が空の一覧を離れる直前のスクロール位置を復元します。検索欄に入力すると、表示中のフォルダとその配下のファイル名・フォルダ名・相対パスを絞り込めます。「正規表現」を有効にすると、名前に JavaScript の正規表現を使えます。
3. 「並び替え」で、一覧や検索結果を名前または更新日時で昇順・降順にできます。フォルダはファイルより先に表示されます。
4. 一覧では画像、PDF の先頭ページ、テキスト（UTF-8 または BOM 付き UTF-16）の冒頭をプレビューできます。ファイルをダブルクリックするか Enter を押すと、拡大プレビューが開きます。「＋」「−」で表示倍率を変更でき、倍率表示を押すと 100% に戻ります。PDF は「前へ」「次へ」、またはページ番号を入力して「移動」で全ページを閲覧できます。対応する形式を読み込めない場合は一覧にファイルの種類をアイコンで表示します。ファイルを右クリックすると、拡張子を除いたファイル名や親フォルダのパスをコピーできます。
5. MP4、M4V、MOV、WebM の動画は一覧や検索結果から開けます。動画をダブルクリックするか Enter を押すと、プレビューで再生・シーク・ファイル名の変更ができます。再生できるコーデックは OS の WebView によって異なります。
6. ファイルやフォルダを右クリックして「ゴミ箱に移動…」を選び、確認画面で「ゴミ箱に移動」を押します。フォルダは中身ごと移動します。共有フォルダなどでゴミ箱を利用できない場合は、エラーを表示します。
7. 一覧からデスクトップ、Finder、エクスプローラーにドラッグするとコピーします。逆に、外からアプリにドロップしたファイルは検索フォルダの直下へ移動します。同じ名前のファイルがある場合は「別名で移動」「上書き」「スキップ」を選びます。

接続が切れた場合も、最後に取得した一覧から検索できます。再接続すると一覧を読み直します。「更新」で手動でも読み直せます。プレビューは接続中に読み込み、起動中のメモリに保持します。

## 開発

Tauri 2（Rust）、Vue 3、Vite を使用しています。Rust 1.90 以降、[pnpm 12.23.0](https://pnpm.io/installation)、[Tauri の開発に必要なツール](https://v2.tauri.app/start/prerequisites/)を用意してください。pnpm が `package.json` の指定に従って Node.js 26.13.1 を取得します。

```sh
pnpm install --frozen-lockfile
pnpm start
```

```sh
pnpm lint
pnpm typecheck
pnpm exec node --test src/search.test.mjs
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

一部の正規表現構文は OS の WebView のバージョンに依存します。

## 配布ファイルの生成

### macOS x64 DMG

ビルドは macOS 上で行います。アプリの動作対象は macOS 13 Ventura 以降です。

```sh
rustup target add x86_64-apple-darwin
pnpm make:mac
```

DMG は `src-tauri/target/x86_64-apple-darwin/release/bundle/dmg/` に生成されます。

### Windows x64 ポータブル EXE

ビルドは Windows 上で行います。EXE の起動には Microsoft Edge WebView2 Runtime が必要です。

```powershell
rustup target add x86_64-pc-windows-msvc
pnpm make:win
```

`src-tauri/target/x86_64-pc-windows-msvc/release/libraries.exe` を直接起動できます。
