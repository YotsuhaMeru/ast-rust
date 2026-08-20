# Artemis AST Native Rust Runtime

Artemis の `.pfs` アーカイブ、または展開済みゲームデータを直接読み込む、Rust 製の独立ランタイムです。

この実装は `system/*.asb`（コンパイル済みスクリプト）や `system/ui/*.lua` を実行しません。ゲーム本編の `script/*.ast` を独自パーサーで読み、タイトル相当のランチャー、描画、音声、入力、選択肢、セーブ機能を Rust 側で提供します。

## 必要環境

- Windows 10/11
- Rust 1.85 以降（Edition 2024）
- Artemis の `root.pfs`（推奨）、または本リポジトリの `original_unpackedgame_files` ディレクトリ

## ビルドと実行

```powershell
cargo build --release
.\target\release\artemis-ast-runtime.exe
```

引数なしの場合、実行ディレクトリに `root.pfs` があれば直接読み込みます。なければ `original_unpackedgame_files` を使用します。起動後は利用可能な AST シナリオを一覧表示します。

PFS を明示して起動する場合:

```powershell
.\target\release\artemis-ast-runtime.exe ".\root.pfs"
```

シナリオも直接指定する場合:

```powershell
.\target\release\artemis-ast-runtime.exe ".\root.pfs" "華乃-01.ast"
```

`root.pfs.000` のような差分パッチは、ベースの `root.pfs` と同じディレクトリから自動検出されます。番号の昇順で重ねられ、同じ論理パスが複数のアーカイブにある場合は番号が最も大きいパッチのファイルが優先されます。差分パッチ自体を第1引数に指定しても、対応するベース PFS と全パッチを自動的に読み込みます。

展開済みアセットルートも引き続き指定できます:

```powershell
.\target\release\artemis-ast-runtime.exe "C:\path\to\unpacked_game" "共通-01.ast"
```

## 操作

### ランチャー

| 操作     | キー                              |
| -------- | --------------------------------- |
| 選択移動 | `↑` / `↓` / `PageUp` / `PageDown` |
| 決定     | `Enter` / `Space` / 左クリック    |
| 終了     | `Escape`                          |

### シナリオ

| 操作                           | キー                                       |
| ------------------------------ | ------------------------------------------ |
| 台詞送り                       | `Enter` / `Space` / 左クリック             |
| オート切替                     | `A`                                        |
| スキップ切替                   | `S`                                        |
| メッセージ表示切替             | `H`                                        |
| クイックセーブ                 | `F5`                                       |
| クイックロード                 | `F9`                                       |
| シナリオ停止                   | `Escape`                                   |
| 動画／スタッフロールのスキップ | `Escape`（スタッフロールは決定操作でも可） |

クイックセーブは、PFS 使用時はベース PFS と同じディレクトリ、展開済みデータ使用時はアセットルートの `rust_savedata.json` に保存します。元エンジンのセーブデータとは独立しており、相互変換は行いません。

## 実装済み機能

- Lua ランタイムを使わない Artemis AST テーブル構文パーサー
  - 配列要素
  - 名前付きフィールド
  - 数値・文字列キー
  - 文字列、数値、真偽値、`nil`
  - Lua/Artemis コメント
- 同梱 218 AST ファイルすべての解析
- AST ブロックと `lang_XXXXX` 本文テーブルの対応付け
- 話者名、本文、改行タグ、ボイス情報の抽出
- 1280×720 論理解像度とリサイズ可能ウィンドウ
- PNG 背景、CG、立ち絵、表情差分の描画
- OGG BGM、SE、ループ環境音、ボイス再生
- `movie` コマンドによる同一ゲームウィンドウ内でのオープニング動画再生（FFmpeg を使用）
- `staffroll` コマンドによるルート別エンディングスタッフロールと専用 BGM
- AST 間遷移、ラベルジャンプ、選択肢
- オート、スキップ、メッセージ非表示
- JSON クイックセーブ／ロード
- 日本語 OTF フォントの直接利用
- AST シナリオ選択ランチャー
- `pfs_upk` の形式を基に Rust で再実装した PF2/PF6/PF8 (`.pfs`) のオンデマンド直接読み込み（外部 `pfs-rs` 依存・事前展開不要）
  - PF8 インデックスから SHA-1 鍵を生成するストリーミング XOR 復号
  - 大きさ・オフセット・ファイル数を検証する破損アーカイブ対策
  - パストラバーサルを拒否する安全な展開 API
  - PF8 作成 API（Rust ライブラリ用。PFS 専用 CLI は提供しません）
- `.pfs.000`、`.pfs.001` など番号付き差分パッチの数値順自動オーバーレイ

## アセット解決規則

AST の論理パスを次の実ディレクトリへ変換します。

| AST パス   | 実パス                    |
| ---------- | ------------------------- |
| `:bg/`     | `image/bg/`               |
| `:cg/`     | `image/cg/`               |
| `:ev/`     | `image/ev/`               |
| `:fg/.../` | `image/fg/.../`           |
| `:sys/`    | `system/adv/`             |
| BGM        | `sound/bgm/`              |
| SE         | `sound/se/`、`sound/bgv/` |
| Voice      | `sound/vo/<character>/`   |

## 互換性上の制限

これは元 Artemis エンジンの完全な再現ではなく、展開済み本編を閲覧・進行するためのクリーンなネイティブ再実装です。

- `eval` や `cond` の Lua 式は現時点では評価しません。複雑なフラグ分岐はランチャーから目的の AST を直接選択してください。
- `fgact`、高度なトランジション、マスク、クエイク、カメラ移動などは簡略化または安全に読み飛ばします。
- `.sli` の高度なループ情報・差分合成は完全再現していません。
- 動画再生には `ffmpeg.exe` が必要です。音声も再生する場合は `ffplay.exe` も必要です。実行ファイルと同じディレクトリ、または `PATH` 上に配置してください。映像はゲームウィンドウ内に表示され、補助プロセスのウィンドウは表示されません。
- バックログ、コンフィグ、ギャラリー、元タイトル UI は未再現です。
- `select` の表示文字列を復元できない形式では、遷移先ファイル名またはラベル名を表示します。
- 元システム Lua にのみ存在するルート解放条件や実績処理は実行しません。

未知の演出コマンドはシナリオ本文の進行を妨げないよう無視されます。

## テスト

```powershell
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

テストには、パーサー単体テスト、本文変換テスト、`original_unpackedgame_files/script` 内の全 AST を解析するコーパステスト、および以下の PFS テストが含まれます。

- PF2/PF6/PF8 ヘッダー検出と異常なサイズの拒否
- PF8 の SHA-1 XOR と 1 MiB チャンク境界をまたぐ暗号位相
- PF8 作成・読み戻し・展開のラウンドトリップ
- 大文字小文字と Windows/Unix 区切りを正規化したエントリー検索
- 展開時の絶対パス、`..`、ドライブ接頭辞などの拒否
- リポジトリに `root.pfs` がある場合の実アーカイブ互換確認
- 番号付きパッチの数値順オーバーレイ

## ソース構成

- `src/lib.rs` — 再利用可能なライブラリ API の入口
- `src/pfs/mod.rs` — PFS 公開 API とベース／差分アーカイブ検出
- `src/pfs/format.rs` — PF2/PF6/PF8 のヘッダー・インデックス解析と境界検証
- `src/pfs/crypto.rs` — PF8 の SHA-1 鍵生成と位置依存 XOR
- `src/pfs/archive.rs` — ストリーミング読み込み、検索、安全な展開
- `src/pfs/writer.rs` — ディレクトリ／個別ファイルからの PF8 作成
- `src/assets.rs` — ディレクトリ/PFS 共通アセットアクセスと差分パッチのオーバーレイ
- `src/parser.rs` — Lua 風 AST テーブル構文パーサー
- `src/ast.rs` — AST を実行用のブロック・コマンド・台詞へ変換
- `src/engine.rs` — シナリオ進行、描画、入力、選択肢、セーブの統括
- `src/engine/audio.rs` — OGG 時間取得と quad-snd 向け音声変換
- `src/engine/media.rs` — FFmpeg 動画デコードとスタッフロール情報
- `src/main.rs` — ウィンドウ初期化、引数処理、ネイティブランチャー

## Credit

[pfs_upk](https://github.com/nextgal/pfs_upk)
[pfs_rs](https://github.com/sakarie9/pfs-rs)

