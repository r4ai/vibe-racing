# 開発ガイド

構造と境界ルールは [architecture.md](architecture.md)。

## 前提環境

| ツール         | バージョン                                       | 用途                       |
| -------------- | ------------------------------------------------ | -------------------------- |
| Rust           | stable（`rust-version` 1.88 以上、edition 2024） | ビルド・テスト             |
| Node.js        | 22 以上                                          | Markdown 等の整形（oxfmt） |
| pnpm           | 12 系（`packageManager` で 12.20.0 に固定）      | 整形ツールの導入           |
| cargo-llvm-cov | 任意                                             | カバレッジ計測             |
| cargo-mutants  | 任意                                             | ミューテーションテスト     |

iRacing・Automobilista 2・Assetto Corsa・Assetto Corsa Competizione・RaceRoom・Le Mans Ultimate・rFactor 2 の共有メモリは Windows のみ（他 OS では `Unsupported`）。
Assetto Corsa の UDP（`--game ac-udp`）、F1 25（`--game f1-25`）、Forza（`--game forza`）、Live for Speed（`--game lfs`）、BeamNG.drive（`--game beamng`）、DiRT（`--game dirt`）はどの OS でも読める。テストは偽のゲームを UDP の loopback に立てる（F1 25 は `vr_f1::fake`、Forza は `vr_forza::fake`、LFS は `vr_lfs::fake` でパケットを作り、InSim は偽の TCP サーバーを立てる）。
Win32 のコードは `rustup target add x86_64-pc-windows-gnu` の後、`cargo check -p vr-iracing -p vr-ams2 -p vr-ac -p vr-acc -p vr-r3e -p vr-rf2 --target x86_64-pc-windows-gnu` で型検査できる。
Linux で `vr-radio` をビルドするには ALSA の開発パッケージ（`libasound2-dev`、`pkg-config`）が必要。

## ビルドと実行

```powershell
cargo build --workspace
```

```powershell
cargo run -q -p vr-cli -- brief --game synthetic --until 600
```

```powershell
cargo run -q -p vr-cli -- serve --game synthetic --speed 10
```

解析用のデータを作る（自車が架空のコースを 60 Hz で走るデモレースを、セッションとして残す）:

```powershell
cargo run -q -p vr-cli -- serve --game demo --speed 20 --keep-sessions
```

自車の車の動きは [`circuit`](../crates/vr-replay/src/circuit.rs) の簡易モデル（グリップ・ダウンフォース・出力・空気抵抗）。周ごとにブレーキの強さとコーナーのグリップが少し変わる。

保存したセッションを解析アプリで開く（既定の保存先、`--sessions` で別の場所）:

```powershell
cargo run -q -p vr-studio
```

解析アプリの画面を場面ごとに PNG へ描画する（デモレースを 2 回残して開く。`target/snapshots/vr-studio-*.png`）:

```powershell
$env:ICED_TEST_BACKEND = "tiny-skia"; cargo run -q -p vr-studio --example screens
```

音声無線を画面無しで 1 問だけ通す（VOICEVOX とエージェントが必要、マイクと文字起こしは不要）:

```powershell
cargo run -q -p vr-radio -- --ask "前との差は？"
```

マイクとスピーカー無しで走らせ続ける（標準入力の 1 行が質問、`# 20` で 20 秒待つ）。見張り・黙る条件・作戦会議の確認用:

```powershell
cargo run -q -p vr-radio --example drive
```

音声無線の応答を評価する手順は [vr-eval](../crates/vr-eval/docs/architecture.md)。

画面を状態ごとに PNG へ描画する（ウィンドウ・デバイス不要）:

```powershell
$env:ICED_TEST_BACKEND = "tiny-skia"; cargo run -q -p vr-radio --example snapshot
```

## 整形

```powershell
cargo fmt --all
```

```powershell
pnpm install --frozen-lockfile; pnpm fmt
```

- 対象外: `target/`、ロックファイル、`*.toml`、`*.ndjson`、`.agents/`、`.claude/`（`.oxfmtrc.json`）
- `proseWrap: preserve`（1 文 1 行を維持）

### npm 依存の取り扱い

ルートの pnpm workspace は整形ツール専用。
サプライチェーン攻撃対策として `pnpm-workspace.yaml` で次を強制。

| 設定                        | 効果                                     |
| --------------------------- | ---------------------------------------- |
| `minimumReleaseAge: 10080`  | 公開から 7 日未満の版を解決しない        |
| `allowBuilds: {}`           | 依存のインストールスクリプトを実行しない |
| `strictDepBuilds: true`     | 未許可のスクリプトを持つ依存が入ると失敗 |
| `trustPolicy: no-downgrade` | 以前の版より発行元の信頼性が低い版を拒否 |
| `blockExoticSubdeps: true`  | 推移的依存に git・tarball URL を許さない |
| `savePrefix: ""`            | 追加時に完全一致の版で固定               |

- pnpm 自体も `packageManager` で版とハッシュを固定
- 依存の追加前に公開日・インストールスクリプト・依存を確認
- GitHub Actions は `pinact run` でコミット SHA に固定

## テスト

```powershell
cargo test --workspace
```

| 対象            | 場所                                        | 方法                                                                                         |
| --------------- | ------------------------------------------- | -------------------------------------------------------------------------------------------- |
| iRacing 読取    | `crates/vr-iracing/src/*.rs` 内の単体テスト | ヘッダ・変数表・データバッファを合成したメモリイメージ                                       |
| セッション YAML | `crates/vr-iracing/src/session_info.rs`     | 不正なドライバー名を含むサンプル                                                             |
| AMS2 読取       | `crates/vr-ams2/src/*.rs` 内の単体テスト    | C の構造体と同じ配置で書いたメモリイメージ。オフセットは SDK の値と照合                      |
| AMS2 → 解析     | `crates/vr-ams2/src/race_tests.rs`          | 3 台が走るメモリイメージを `RaceState` に通した差・燃費・セクター                            |
| R3E 読取        | `crates/vr-r3e/src/*.rs` 内の単体テスト     | `r3e.h` と同じ配置で書いたメモリイメージ。大きさ・オフセットは公式の値と照合                 |
| R3E → 解析      | `crates/vr-r3e/src/race_tests.rs`           | 全車が走るメモリイメージを `RaceState` に通した周回・燃費・差・ピット                        |
| ACC 読取        | `crates/vr-acc/src/*.rs` 内の単体テスト     | ACC の構造と同じ配置で書いたメモリイメージ、ループバックの偽ゲームとの放送の送受信           |
| ACC → 解析      | `crates/vr-acc/src/race_tests.rs`           | 全車が走るページと放送を `RaceState` に通した周回・燃費・差・ピット                          |
| LMU・rF2 読取   | `crates/vr-rf2/src/*.rs` 内の単体テスト     | ISI の構造と同じ配置で書いたメモリイメージ、REST の応答の写し                                |
| LMU・rF2 → 解析 | `crates/vr-rf2/src/race_tests.rs`           | 全車が走るメモリイメージを `RaceState` に通した周回・燃費・差・ピット                        |
| F1 25 読取      | `crates/vr-f1/src/*.rs` 内の単体テスト      | 公式の構造体と同じ配置で書いたパケット。大きさ・オフセットは仕様の値と照合                   |
| F1 25 → 解析    | `crates/vr-f1/tests/engine.rs`              | 2 台が走るパケット列を `RaceState` に通した周回・燃費・セクター                              |
| Forza 読取      | `crates/vr-forza/src/*.rs` 内の単体テスト   | 公式の配置で書いた各形式のパケット。大きさ・オフセットは仕様の値と照合                       |
| Forza → 解析    | `crates/vr-forza/tests/engine.rs`           | 3 周のパケット列を `RaceState` に通した周回・ベストラップ・燃料が無いこと                    |
| LFS 読取        | `crates/vr-lfs/src/**/*.rs` 内の単体テスト  | 公式の配置で書いた OutGauge・OutSim・InSim のパケット、loopback の UDP と偽の InSim サーバー |
| LFS → 解析      | `crates/vr-lfs/tests/engine.rs`             | 5 周のレースを `RaceState` に通した周回・差・ピットの出入り・グリッド                        |
| 解析（物語）    | `crates/vr-engine/tests/engine.rs`          | 合成レース 1 本を通した周回・燃費・ギャップ・イベント                                        |
| 解析（境界値）  | `crates/vr-engine/tests/scenarios.rs`       | 手組みのフレームによる練習走行・マルチクラス・時間制レース・閾値                             |
| テキスト整形    | `crates/vr-engine/src/render.rs`            | 構築したレポートに対する期待文字列                                                           |
| 区間・今の差    | `crates/vr-engine/tests/timing.rs`          | 一定速度で走る車のフレームによる区間タイム・差・走行順・欠落                                 |
| 定型の答え      | `crates/vr-engine/tests/speech.rs`          | 作ったレポートに対する文の完全一致                                                           |
| 車・挙動        | `crates/vr-engine/tests/car.rs`             | 手組みのフレームによる挙動・警告・車内設定・セッション記録                                   |
| セッション保存  | `crates/vr-server/tests/sessions.rs`        | 保存・検索・結合、無応答のゲームの開き直し                                                   |
| 記録・再生      | `crates/vr-replay/tests/replay.rs`          | 往復、間引き、ペーシング、壊れた入力                                                         |
| サーバー        | `crates/vr-server/tests/http.rs`            | コレクター・HTTP 全エンドポイント・SSE・discovery                                            |
| CLI             | `crates/vr-cli/tests/cli.rs`                | 実バイナリを起動。`vr serve` 子プロセス経由も含む                                            |
| 依存の向き      | `crates/vr-cli/tests/architecture.rs`       | `cargo metadata` の crate 間依存を許可表と照合                                               |
| 音声無線        | `crates/vr-radio/src/*.rs` 内の単体テスト   | 偽の HTTP サーバー、プロセス内の偽 ACP エージェント、偽デバイス                              |

CLI テストは `VR_DISCOVERY` を一時ファイルに向け、手元の `vr serve` と干渉しない。

### 品質基準

- 分岐・閾値は境界の両側を期待値で検証（`> 0` ではなく）
- 推定・欠損（`None`、`basis`、`mode`）も検証
- 不具合修正は再現テストから

## カバレッジ

```powershell
cargo llvm-cov --workspace --summary-only
```

主な未到達: Win32 マッピング（`crates/vr-iracing/src/shm.rs`、`crates/vr-ams2/src/shm.rs`、`crates/vr-ac/src/pages.rs`）、音声デバイス（`crates/vr-radio/src/audio.rs`）、`vr-radio` の `main.rs`、Ctrl-C で終わる経路。
CI はこれらを除いた行カバレッジ 90% 未満で失敗する。

## ミューテーションテスト

```powershell
cargo mutants -p vr-engine -p vr-iracing -p vr-ams2 -p vr-f1 -p vr-dirt -p vr-forza -p vr-lfs -p vr-r3e -p vr-rf2 -p vr-acc -p vr-replay -p vr-radio -j 6
```

差分のみ:

```powershell
git diff main > mutants.diff; cargo mutants --in-diff mutants.diff -j 6
```

- 生存ミュータント: `mutants.out/missed.txt`
- 生存したらテストを追加。等価ミュータントと実機専用の関数は `.cargo/mutants.toml` に理由付きで除外

## CI

`.github/workflows/ci.yml`。

| ジョブ         | 内容                                                                                   |
| -------------- | -------------------------------------------------------------------------------------- |
| `test`         | fmt・clippy・テスト（Windows と Linux）                                                |
| `architecture` | crate 間依存の向き                                                                     |
| `coverage`     | `cargo llvm-cov`、行 90% 未満で失敗。`lcov.info` を成果物に保存                        |
| `mutants`      | PR は差分のみ、毎週の定期実行と手動実行は全体。8 分割で並列、各 6 時間まで。生存で失敗 |
| `format`       | oxfmt                                                                                  |

## 記録データ

```powershell
vr serve --record race.ndjson
```

```powershell
vr brief --file race.ndjson --until 1200
```

- 正規化 `Frame` の NDJSON、既定 10 Hz（`--record-hz`）
- ドライバー名を含むため、コミットする場合は匿名化（`fixtures/` 以外の `*.ndjson` は gitignore 済み）

## ログ

`vr serve` / `vr record` は stderr に `info` 以上。`VR_LOG`（EnvFilter 書式）で変更。

```powershell
$env:VR_LOG = "debug"; vr serve
```
