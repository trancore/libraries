# 📚 Libraries

![アプリケーション画像](/doc/assets/libraries.png)

## 📡 使用ライブラリ・フレームワーク

| ライブラリ・フレームワーク | バージョン  | 用途                                   |
| -------------------------- | ----------- | -------------------------------------- |
| Node.js                    | 26.13.1 LTS | 開発・ビルド用の JavaScript ランタイム |
| npm                        | 11.20.0     | パッケージ管理                         |
| Electron                   | 45.5.0      | デスクトップアプリケーションの実行     |
| Electron Forge             | 8.0.1       | 開発時の起動とアプリのビルド           |
| Electron Builder           | 26.18.0     | 配布ファイルの生成                     |
| Vite                       | 8.4.0       | ソースコードのバンドル                 |
| TypeScript                 | 6.0.3       | 静的型チェック                         |
| Vue.js                     | 3.5.46      | フロントエンド                         |

Node.js と npm のバージョンは Volta で固定しています。macOS では 13 Ventura 以降で動作します。

## ❓ What's Libraries?

任意のディレクトリパス内にあるファイルを任意の文字列で検索できるアプリケーションです。

そのディレクトリに保存されているファイルのファイル名を出力します。

## 開発

```zsh
npm ci
npm start
```

```zsh
npm run lint
npm run typecheck
```

## 📦 パッケージ化

Electron Forge で main、preload、レンダラーをビルドします。

```zsh
npm run package
```

続けて、Electron Builder で配布ファイルを生成します。成果物は `dist/` に出力されます。

```zsh
# macOS x64 DMG
npm run make:mac -- --publish never

# Windows x64 ポータブル EXE
npm run make:win -- --publish never
```
