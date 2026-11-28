# 📚 Libraries

![アプリケーション画像](/doc/assets/libraries.png)

指定したディレクトリとその配下から、名前が検索語に一致する PDF を探すデスクトップアプリです。検索語には JavaScript の正規表現を使えます。結果をクリックすると、そのファイルがあるディレクトリのパスがクリップボードにコピーされます。

## 開発

Tauri 2（Rust）、Vue 3、Vite を使用しています。Rust 1.90 以降、[pnpm 12.23.0](https://pnpm.io/installation)、[Tauri の開発に必要なツール](https://v2.tauri.app/start/prerequisites/)を用意してください。pnpm が `package.json` の指定に従って Node.js 26.13.1 を取得します。

```sh
pnpm install --frozen-lockfile
pnpm start
```

```sh
pnpm lint
pnpm typecheck
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

旧版から移行する場合は、初回に検索対象のディレクトリを入力してください。後読みなど一部の正規表現構文は OS の WebView のバージョンに依存します。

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
