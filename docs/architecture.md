# アーキテクチャ

## 概要と基本概念

ゲームのテレメトリを解析し、エージェントの無線回答に必要な情報を返す CLI `vr`。
ゲーム固有の処理は入力アダプタに限定し、問い合わせは `RaceApi` に一本化。
音声無線アプリ `vr-radio` は、声をエージェントに渡し、返答を読み上げる。

### 基本モデル

- **正規化フレーム**: `Frame`（SI 単位、未対応項目は `None`）
- **テレメトリソース**: `Frame` を返す `TelemetrySource`。ライブ・記録再生・合成レースが実装
- **レース状態**: `RaceState` が周回・燃費・ギャップ推移・イベントを蓄積
- **付随データ**: `Extras`。毎フレームには重い値（ゲームの全変数・セッション情報・セットアップ）を約 1 秒ごとに取得
- **セッション記録**: `SessionRecord`。セッションの結果・周回・イベント・挙動を 1 ファイルに保存
- **問い合わせ API**: `RaceApi`。レスポンス型は JSON の互換契約

### 設計目標

- **応答性**: 1 コマンド・数十 ms で回答（`vr brief`）
- **拡張性**: ゲーム追加はアダプタ crate 1 つ、フロントエンド追加は `RaceApi` の利用のみ
- **正確さ**: 推定値と実測値を区別（`basis`・`mode`・`history`・`age_ms`）
- **ゲーム無しで検証可能**: 合成レースと記録再生

### 用語

| 用語               | 定義                                                                                                           |
| ------------------ | -------------------------------------------------------------------------------------------------------------- |
| 常駐コレクター     | `vr serve` 内でソースを読み続けるスレッド                                                                      |
| ワンショット       | サーバー無しで共有メモリを 1 回だけ読む動作。履歴なし                                                          |
| クリーンラップ     | ピットレーン通過も黄旗もコース外も無い周。平均ペースの母集団（燃費はコース外の周も使う）                       |
| ギャップ推移       | 自車のライン通過ごとに記録した他車との差の変化量（秒/周）。どちらかのピットより後だけ                          |
| 近傍車             | 自車の ±2 位以内（マルチクラスではクラス内）。クラスのトップとともに、他車のピット・タイヤ交換のイベントの対象 |
| 挙動の傾向         | 入力と車の動きから推定した、アンダー・オーバー・空転・ロックの時間（秒/周）                                    |
| 車内設定           | 走行中に変えられる項目（`Control`）。BB・TC など                                                               |
| タイムの落ち       | スティント内で 1 周ごとに遅くなる秒数。タイヤの劣化から燃料の軽さを差し引いた実測                              |
| ピットロス         | ストップ 1 回の損失。ラップの実測から求める                                                                    |
| 四輪の実測         | 記録ファイルにだけある車輪ごとの値（`Wheels`）から求めたロック・車高など                                       |
| ライブ値           | 刻々と変わる値を平らな数値の組にしたもの（`vr live`）。直前 120 秒を毎秒 20 行保持                             |
| discovery ファイル | `vr serve` が書く `server.json`。CLI はここから URL を取得                                                     |

## 階層構造と実行時アーキテクチャ

### 全体の階層構造

```mermaid
flowchart TB
    subgraph Frontend["フロントエンド層"]
        CLI["vr-cli<br/>コマンド・出力形式・バックエンド選択"]
        Server["vr-server<br/>常駐コレクター・HTTP API"]
    end
    subgraph Analysis["解析層"]
        Api["RaceApi<br/>問い合わせ契約"]
        State["RaceState<br/>周回・燃費・ギャップ・イベント"]
        Render["render<br/>無線向けテキスト"]
        Api --> State
        Render --> Api
    end
    subgraph Adapter["入力アダプタ層"]
        IR["vr-iracing<br/>共有メモリ・セッション YAML"]
        AMS2["vr-ams2<br/>共有メモリ（PCARS2 形式）"]
        AC["vr-ac<br/>共有メモリ・UDP・結果ファイル"]
        F1["vr-f1<br/>UDP（F1 25）"]
        FORZA["vr-forza<br/>UDP（Forza）"]
        DIRT["vr-dirt<br/>UDP（DiRT）"]
        LFS["vr-lfs<br/>UDP・InSim TCP（LFS）"]
        R3E["vr-r3e<br/>共有メモリ（RaceRoom）"]
        ACC["vr-acc<br/>共有メモリ・放送 UDP（ACC）"]
        RF2["vr-rf2<br/>共有メモリ・REST（LMU・rF2）"]
        Replay["vr-replay<br/>NDJSON 再生・合成レース"]
    end
    Core["vr-core<br/>Frame・TelemetrySource"]

    Frontend --> Analysis
    Frontend --> Adapter
    Analysis --> Core
    Adapter --> Core
```

- 解析層はアダプタに依存しない（`vr-engine` → `vr-replay` はテストのみ）
- アダプタは `crates/vr-cli/src/sources.rs` が `SourceFactory` として注入

### 実行時の構成

```mermaid
flowchart LR
    Game["iRacing / AMS2 / Assetto Corsa / ACC / RaceRoom / LMU / rF2 / F1 25 / Forza / LFS<br/>（共有メモリ・UDP・TCP）"]
    subgraph Serve["vr serve プロセス"]
        Col["コレクタースレッド"]
        St[("RaceState<br/>RwLock")]
        Http["HTTP サーバー<br/>tokio・127.0.0.1"]
        Col -->|ingest| St
        Http -->|read| St
        Col -->|broadcast| Http
    end
    Radio["vr-radio<br/>（音声無線）"]
    Studio["vr-studio<br/>（解析アプリ）"]
    Saved[("保存済みセッション<br/>JSON・Parquet")]
    Agent["Claude Code / Codex"]
    Vr["vr コマンド<br/>（短命プロセス）"]
    Disc[("server.json")]
    Rec[("記録 NDJSON")]

    Game -->|60 Hz| Col
    Col -.->|--record| Rec
    Http -.->|起動時に書込| Disc
    Radio -->|ACP stdio| Agent
    Http -.->|セッション終了時| Saved
    Studio -->|読取| Saved
    Agent -->|実行| Vr
    Vr -.->|URL 取得| Disc
    Vr -->|GET /v1/*| Http
    Vr -.->|サーバー無し| Game
```

| 実行単位           | 技術形態      | 役割                                                  | 生存期間               |
| ------------------ | ------------- | ----------------------------------------------------- | ---------------------- |
| `vr serve`         | 単一プロセス  | 収集・集計・API 提供                                  | 走行セッション中ずっと |
| コレクタースレッド | `std::thread` | ソースの読取と `RaceState` 更新、切断時の再接続       | `vr serve` と同じ      |
| 書き出しスレッド   | `std::thread` | 保存する走行データ（lake）の Parquet への書き出し     | 接続 1 回ごと          |
| HTTP サーバー      | tokio + axum  | `RaceApi` の JSON 公開、SSE 配信                      | `vr serve` と同じ      |
| `vr <query>`       | 短命プロセス  | サーバーへの問い合わせ<br/>またはワンショット読取     | 1 コマンド             |
| `vr-radio`         | GUI プロセス  | 音声入力・エージェント呼出・読み上げ                  | 利用者が閉じるまで     |
| `vr-studio`        | GUI プロセス  | 保存済みセッションの一覧・周の比較・AI ダッシュボード | 利用者が閉じるまで     |

### 境界と永続化

| 境界           | 方式                                                                                                                                                                                                                                                             | 所有者                                                                                                                                                                        |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| ゲーム → `vr`  | iRacing 共有メモリ `Local\IRSDKMemMapFileName`（読取専用）<br/>と新データ通知イベント                                                                                                                                                                            | iRacing                                                                                                                                                                       |
| ゲーム → `vr`  | Automobilista 2 共有メモリ `$pcars2$`（読取専用）。通知は無く、書込の前後で進む番号を見る                                                                                                                                                                        | Automobilista 2                                                                                                                                                               |
| ゲーム → `vr`  | Assetto Corsa 共有メモリ `Local\acpmf_*`（読取専用、4 ms ごとに確認）<br/>または UDP 9996、`race_out.json`（[一覧](../crates/vr-ac/docs/data.md)）                                                                                                               | Assetto Corsa・CrewChief のアプリ                                                                                                                                             |
| ゲーム → `vr`  | F1 25 の UDP 20777（形式 2025）を待ち受け。`vr` からは送らない（[一覧](../crates/vr-f1/docs/data.md)）                                                                                                                                                           | F1 25                                                                                                                                                                         |
| ゲーム → `vr`  | Forza の Data Out（UDP、慣例で 5300）を待ち受け。パケットの長さで Sled・Dash・Horizon・Motorsport（2023）を見分ける（[一覧](../crates/vr-forza/docs/data.md)）                                                                                                   | Forza Motorsport・Forza Horizon                                                                                                                                               |
| ゲーム → `vr`  | DiRT Rally 2.0・DiRT Rally・DiRT 4 の「extradata 3」（UDP 20777）を待ち受け。264 バイトのパケットだけを読む（[一覧](../crates/vr-dirt/docs/data.md)）                                                                                                            | DiRT Rally 2.0・DiRT Rally・DiRT 4                                                                                                                                            |
| ゲーム → `vr`  | Live for Speed の OutGauge（UDP 30000）・OutSim（UDP 30001）を待ち受け、InSim（TCP 29999）につないで全車の状態を尋ねる。どれも省略できる（[一覧](../crates/vr-lfs/docs/data.md)）。BeamNG.drive の OutGauge・OutSim（UDP 4444）も同じ読み方で読む                | Live for Speed・BeamNG.drive                                                                                                                                                  |
| ゲーム → `vr`  | RaceRoom 共有メモリ `$R3E`（読取専用）。物理の刻みを複製の前後で比べ、書きかけを捨てる（[一覧](../crates/vr-r3e/docs/data.md)）                                                                                                                                  | RaceRoom                                                                                                                                                                      |
| ゲーム → `vr`  | Assetto Corsa Competizione 共有メモリ `Local\acpmf_*`（読取専用、Assetto Corsa と同名なので版で見分ける）と放送プロトコル UDP（既定 9000、`broadcasting.json` の設定で接続）（[一覧](../crates/vr-acc/docs/data.md)）                                            | Assetto Corsa Competizione                                                                                                                                                    |
| ゲーム → `vr`  | Le Mans Ultimate 共有メモリ `LMU_Data` と REST `localhost:6397`（ピットメニュー）、rFactor 2 はプラグインの `$rFactor2SMMP_*$`（読取専用、[一覧](../crates/vr-rf2/docs/data.md)）                                                                                | Le Mans Ultimate・rFactor 2                                                                                                                                                   |
| CLI → サーバー | HTTP/JSON、`127.0.0.1` 限定、既定ポート 47800                                                                                                                                                                                                                    | `vr-server`                                                                                                                                                                   |
| 過去の画面     | `/v1/sessions`、周の波形 `…/laps`。読み取り専用。画面は `vr-studio`（保存先を直接読む）                                                                                                                                                                          | `vr-server`                                                                                                                                                                   |
| イベント配信   | SSE `/v1/events/stream`（event 名 `race`）                                                                                                                                                                                                                       | `vr-server`                                                                                                                                                                   |
| サーバー発見   | `%LOCALAPPDATA%\vibe-racing\server.json`<br/>（`VR_DISCOVERY` で上書き）                                                                                                                                                                                         | 書いた `vr serve`。終了時に自 PID のものだけ削除                                                                                                                              |
| 記録           | 正規化 `Frame` の NDJSON（既定 10 Hz に間引き）                                                                                                                                                                                                                  | 利用者                                                                                                                                                                        |
| セッション     | `%LOCALAPPDATA%\vibe-racing\sessions\<id>.json.zst`<br/>（`VR_SESSIONS` で上書き）                                                                                                                                                                               | `vr serve` が 30 秒ごと・終了時・切断時に保存                                                                                                                                 |
| 周の波形       | 同じ場所の `<id>.laps\`（1 周 1 ファイル、zstd で約 13 KB）                                                                                                                                                                                                      | 周の終わりに保存。距離で 1000 点に揃える                                                                                                                                      |
| 走行の全記録   | 同じ場所の `<id>.lake\`（Parquet。`telemetry` 自車の毎フレームの全項目、`cars` 全車 10 Hz、`conditions` 天候とセッション 1 Hz、`channels` ゲームの全変数 1 Hz、`controls` 車内設定の変更、`corners` 周ごとのコーナー、`crossings` 全車が各コーナーに入った時刻） | `vr serve` が 5 秒ごと・周の終わり・切断時に書き足す（表ごとに 64 個たまった小さなファイルは 1 つにまとめ、セッションの終わりに表ごとに 1 つへ封印する）。読むのは `vr query` |
| ボタン割り当て | `%LOCALAPPDATA%\vibe-racing\bindings\<名前>.json`（`VR_BINDINGS` で上書き）。各ゲームの操作設定ファイルへ書き込む（[bindings.md](bindings.md)）                                                                                                                  | `vr bind` と解析アプリの「操作」画面（`vr-bind`）。書き込み前に元のファイルを `.bak` で残す                                                                                                                           |

`vr query` は、保存したファイルを埋め込みの DuckDB で読む（[`lake`](../crates/vr-server/src/lake/mod.rs)）。別のサーバーは置かない。
Parquet は一度書いたら変えないファイルを足していく。書き途中は別名で書いて名前を変えるので、読み手が半端なファイルを見ることはない。
`laps`・`events`・`sessions` の表は、セッションの JSON をそのまま読む。
集計の間違いが多い計算（ピット・黄旗・1 周目を除いたペース、コーナーごとのロス合計、出来事の周）は、`lap_stats`・`corner_stats`・`events.lap` として用意する。
`crossings` は全車のコーナーの境目の通過を毎フレーム補間して記録し、`car_corners`（全車の周ごとのコーナータイム）と `corner_field`（コーナーごとに自分と最速の車）になる。名前のないコースは 1 周を 20 等分する。
`brakes` は自車の毎フレームから、止まるたびのブレーキの踏み始め・離し・最低速度・アクセルを戻した位置を求める（約 1 m 単位）。
書く表の列は [`columns`](../crates/vr-server/src/lake/columns.rs) の一覧 1 つから、表の作成・行の値・`vr query --schema` の説明を作る。列を足しても古いファイルは読める（無い列は NULL）。
`pit_stops`・`stints`・`lap_health` は、全車のピット、ピットの間のスティント、自車の周ごとの温度と摩耗をまとめる。
`vr serve` が動いていれば、`now_*` の表（全車・自車・セッション・天候・ゲームの全変数）で今この瞬間の状態も SQL で読める。CLI がサーバーから取り、その問い合わせの間だけ表にする。
問い合わせは読み取り専用で、1 文の SELECT（WITH・FROM・DESCRIBE・SUMMARIZE・SHOW）だけ、20 秒・200 行まで。
走行中の無線の即答は今までどおり `RaceState` から計算し、SQL は調べ物とレース後の集計に使う。
保存の形式と容量の根拠は [storage.md](storage.md)。実数は列ごとの固定小数点で書き、セッションの終わりに表ごとに 1 つのファイルへ封印する。
`vr sessions lake` は、`vr query` 以前に残した周の波形から `corners` を作り、古い形式の走行を今の形式に書き直す（書き込み中の走行は除く）。

`RaceState` はメモリ上のみ。`vr serve` の停止で、走行中の平均や推移は消える。保存済みのセッションは残り、再起動後の同じセッションと結合する。

## コードマップと依存関係

### 依存の向き

```mermaid
flowchart BT
    core[vr-core]
    iracing[vr-iracing] --> core
    ams2[vr-ams2] --> core
    assetto[vr-ac] --> core
    f1[vr-f1] --> core
    forza[vr-forza] --> core
    dirt[vr-dirt] --> core
    lfs[vr-lfs] --> core
    r3e[vr-r3e] --> core
    acc[vr-acc] --> core
    rf2[vr-rf2] --> core
    replay[vr-replay] --> core
    engine[vr-engine] --> core
    server[vr-server] --> engine
    server --> replay
    server --> core
    lab[vr-lab] --> server
    lab --> engine
    lab --> core
    cli[vr-cli] --> server
    cli --> lab
    cli --> engine
    cli --> iracing
    cli --> ams2
    cli --> assetto
    cli --> f1
    cli --> forza
    cli --> dirt
    cli --> lfs
    cli --> r3e
    cli --> acc
    cli --> rf2
    cli --> replay
    cli --> core
    bind[vr-bind] --> assetto
    bind --> acc
    bind --> iracing
    bind --> f1
    bind --> core
    cli --> bind
    studio --> bind
    studio[vr-studio] --> lab
    studio --> server
    studio --> engine
    studio --> agent[vr-agent]
    radio[vr-radio] --> agent
```

- `vr-server` → `vr-replay` は記録（`Recorder`）用
- `vr-lab` は保存済みセッションの解析。ネイティブ解析アプリと `vr lab` が同じ数値を使う
- `vr-studio` は `vr-lab` の上の画面だけ。計算を持たない。`vr-server` はセッションの保存先（`SessionStore`）に使う
- `vr-agent` はエージェント（Claude Code など）との ACP セッションと権限の自動応答。無線と解析アプリの AI ダッシュボードが同じものを使う。workspace の他の crate に依存しない
- `vr-bind` はボタン割り当てのプロファイルの保存と、各ゲームの操作設定ファイルへの書き込み。`vr bind` と解析アプリの「操作」画面が同じものを使う。テレメトリは扱わないので、解析アプリがアダプタに触れるのはこの crate 経由だけ
- `vr-radio` は `vr-agent` だけに依存する。テレメトリはエージェントが `vr` で取得
- 許可する依存は [`crates/vr-cli/tests/architecture.rs`](../crates/vr-cli/tests/architecture.rs) が `cargo metadata` で検査（dev-dependencies は対象外）

### 構成要素の対応

| 層     | パス                                                                      | 責務                                                                                                                                                                                       | 変更頻度 |
| ------ | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------- |
| 共通型 | [`crates/vr-core`](../crates/vr-core)                                     | `Frame`・`TelemetrySource`・`Capabilities`、C 構造体の配置（`layout`）、共有メモリの読取（`shm`）                                                                                          | 低       |
| 入力   | [`crates/vr-iracing`](../crates/vr-iracing)                               | ヘッダ・変数表の解析、YAML サニタイズ、`Frame` 変換、Win32 マッピング                                                                                                                      | 中       |
| 入力   | [`crates/vr-ac`](../crates/vr-ac)                                         | 全ページ・UDP の配置、`Frame` 変換、セッションの時計、Win32 マッピング                                                                                                                     | 中       |
| 入力   | [`crates/vr-f1`](../crates/vr-f1)                                         | パケットの配置、最新のパケットの保持、`Frame` 変換、UDP の待ち受け                                                                                                                         | 中       |
| 入力   | [`crates/vr-forza`](../crates/vr-forza)                                   | パケットの配置・形式の判定、`Frame` 変換、UDP の待ち受け                                                                                                                                   | 中       |
| 入力   | [`crates/vr-dirt`](../crates/vr-dirt)                                     | パケットの配置、`Frame` 変換、UDP の待ち受け                                                                                                                                               | 中       |
| 入力   | [`crates/vr-lfs`](../crates/vr-lfs)                                       | パケットの配置、InSim の接続とレースの組み立て、`Frame` 変換、UDP の待ち受け                                                                                                               | 中       |
| 入力   | [`crates/vr-ams2`](../crates/vr-ams2)                                     | 共有メモリの配置・版の判定、`Frame` 変換、ゲームが出さない値の補完<br/>（[項目一覧](../crates/vr-ams2/docs/telemetry.md)）                                                                 | 中       |
| 入力   | [`crates/vr-r3e`](../crates/vr-r3e)                                       | 共有メモリの配置・版の判定、`Frame` 変換、`-1` の番兵値を `None` に<br/>（[項目一覧](../crates/vr-r3e/docs/data.md)）                                                                      | 中       |
| 入力   | [`crates/vr-acc`](../crates/vr-acc)                                       | ページの配置・Assetto Corsa との判別、放送プロトコルの送受信、`Frame` 変換<br/>（[項目一覧](../crates/vr-acc/docs/data.md)）                                                               | 中       |
| 入力   | [`crates/vr-rf2`](../crates/vr-rf2)                                       | ISI の構造の配置（両ゲーム共通）、`Frame` 変換、LMU の REST のピットメニュー<br/>（[項目一覧](../crates/vr-rf2/docs/data.md)）                                                             | 中       |
| 入力   | [`crates/vr-replay`](../crates/vr-replay)                                 | NDJSON 記録・再生、ペーシング、合成レース                                                                                                                                                  | 低       |
| 解析   | [`crates/vr-engine/src/state.rs`](../crates/vr-engine/src/state.rs)       | 周回確定、燃費・ギャップ・近傍車、イベント検出                                                                                                                                             | 高       |
| 解析   | [`crates/vr-engine/src/api.rs`](../crates/vr-engine/src/api.rs)           | `RaceApi` と引数型、`SharedState` への委譲                                                                                                                                                 | 中       |
| 解析   | [`crates/vr-engine/src/report.rs`](../crates/vr-engine/src/report.rs)     | レスポンス型（JSON 契約）                                                                                                                                                                  | 低       |
| 解析   | [`crates/vr-engine/src/render.rs`](../crates/vr-engine/src/render.rs)     | エージェント向けテキスト整形                                                                                                                                                               | 中       |
| 解析   | [`crates/vr-engine/src/handling.rs`](../crates/vr-engine/src/handling.rs) | 挙動の傾向の推定                                                                                                                                                                           | 中       |
| 解析   | [`crates/vr-engine/src/trace.rs`](../crates/vr-engine/src/trace.rs)       | 周ごとの波形、コーナーの比較（`vr sessions corners`）                                                                                                                                      | 中       |
| 解析   | [`crates/vr-engine/src/strategy.rs`](../crates/vr-engine/src/strategy.rs) | 落ち方、ピットロス、止まる周の案、アンダーカット                                                                                                                                           | 中       |
| 解析   | [`crates/vr-engine/src/timing.rs`](../crates/vr-engine/src/timing.rs)     | 全車の通過時刻、区間タイム、今この瞬間の差                                                                                                                                                 | 中       |
| 解析   | [`crates/vr-engine/src/forecast.rs`](../crates/vr-engine/src/forecast.rs) | このままの着順、誰といつ会うか（`vr forecast`）                                                                                                                                            | 中       |
| 解析   | [`crates/vr-engine/src/speech.rs`](../crates/vr-engine/src/speech.rs)     | 決まった質問への日本語の結論（`vr say`）                                                                                                                                                   | 中       |
| 解析   | [`crates/vr-engine/src/live.rs`](../crates/vr-engine/src/live.rs)         | ライブ値                                                                                                                                                                                   | 低       |
| 解析   | [`crates/vr-engine/src/alerts.rs`](../crates/vr-engine/src/alerts.rs)     | 聞かれずに伝えること（ファステストラップ、ペナルティ、タイヤ・ブレーキ温度、摩耗、空気の抜け、ロック、部位の損傷、エンスト、ピットウィンドウ、義務ピット、ピット作業、トラフィック、残り） | 中       |
| 解析   | [`crates/vr-engine/src/driver.rs`](../crates/vr-engine/src/driver.rs)     | 1 台の詳細、車の指し方（番号・`ahead`・`p3`・名前）（`vr driver`）                                                                                                                         | 中       |
| 解析   | [`crates/vr-engine/src/rival.rs`](../crates/vr-engine/src/rival.rs)       | 指名したライバルの追跡（毎周の `rival`、ライブ値 `rival_*`）。読むのは `RaceApi::rival`、指名は `POST /v1/rival`（`vr rival`）                                                             | 低       |
| 解析   | [`crates/vr-engine/src/select.rs`](../crates/vr-engine/src/select.rs)     | 答えから値を選ぶパス（`--select`、`?select=`）                                                                                                                                             | 低       |
| 解析   | [`crates/vr-engine/src/chassis.rs`](../crates/vr-engine/src/chassis.rs)   | 四輪の実測の集計                                                                                                                                                                           | 中       |
| 解析   | [`crates/vr-engine/src/garage.rs`](../crates/vr-engine/src/garage.rs)     | ガレージの打ち手、変更の前後・走行どうしの比較                                                                                                                                             | 中       |
| 解析   | [`crates/vr-engine/src/advice.rs`](../crates/vr-engine/src/advice.rs)     | 傾向からの変更案（経験則）                                                                                                                                                                 | 中       |
| 解析   | [`crates/vr-engine/src/archive.rs`](../crates/vr-engine/src/archive.rs)   | `SessionRecord` の作成と結合                                                                                                                                                               | 低       |
| 配信   | [`crates/vr-server`](../crates/vr-server)                                 | コレクター、HTTP・SSE、discovery、セッションの保存                                                                                                                                         | 低       |
| 配信   | [`crates/vr-server/src/lake`](../crates/vr-server/src/lake)               | 走行の全記録（Parquet）と SQL の問い合わせ（`vr query`、DuckDB）                                                                                                                           | 中       |
| 配信   | [`crates/vr-server/src/control.rs`](../crates/vr-server/src/control.rs)   | ゲームへの指示の権限（`control.json`）、キー操作での設定変更、セットアップファイルを車のフォルダへ、`POST /v1/control`                                                                     | 中       |
| 設定   | [`crates/vr-bind`](../crates/vr-bind)                                     | ボタン割り当てのプロファイル（保存・取り込み・各ゲームへの書き込み、手順の表示）                                                                                                             | 中       |
| 解析   | [`crates/vr-lab`](../crates/vr-lab)                                       | 保存済みセッションの解析: ライブラリ（タグ・容量）、周の全チャンネルを距離で揃える、区間ごとの差と理論ベスト、統計・ヒストグラム・散布図                                                   | 中       |
| 画面   | [`crates/vr-studio`](../crates/vr-studio)                                 | 解析アプリ（iced・shadcn-iced）: セッション一覧、周の重ね描き・デルタ・走行ライン・区間表                                                                                                  | 高       |
| 入力   | [`crates/vr-iracing/src/control.rs`](../crates/vr-iracing/src/control.rs) | iRacing のブロードキャストメッセージ（ピット指示・マクロ・記録）、車のセットアップフォルダ                                                                                                 | 中       |
| CLI    | [`crates/vr-cli`](../crates/vr-cli)                                       | コマンド定義、ソース登録、バックエンド選択、`doctor`、スキル同梱                                                                                                                           | 中       |
| CLI    | [`crates/vr-cli/src/mcp.rs`](../crates/vr-cli/src/mcp.rs)                 | MCP サーバー（`vr mcp`）: コマンドからツール、呼び出しを `vr` の実行に                                                                                                                     | 中       |
| スキル | [`skills/race-engineer`](../skills/race-engineer)                         | エージェントの手順と返答規範（`vr` バイナリに埋め込み）                                                                                                                                    | 中       |
| 評価   | [`crates/vr-eval`](../crates/vr-eval)                                     | 音声無線の端から端までの評価                                                                                                                                                               | 中       |
| 音声   | [`crates/vr-agent`](../crates/vr-agent)                                   | ACP クライアント（1 本の長いセッション）・権限の自動応答・Windows でのコマンド解決（無線と AI ダッシュボードで共有）                                                                       | 低       |
| 音声   | [`crates/vr-radio`](../crates/vr-radio)                                   | 録音・文字起こし・ACP クライアント・VOICEVOX 読み上げ・画面                                                                                                                                | 中       |

## 設計上の不変条件

- **ゲーム非依存の境界**: ゲーム固有の値（iRacing のビットフィールド、kg/h、`-1` や `604800` の番兵値、Assetto Corsa の psi・左手系の軸・ms、F1 25 の kg の燃料・RL 始まりの車輪の順）はアダプタ内で正規化。`Extras` の `channels`・`info` だけはゲームの名前のまま通し、解析には使わない
- **共通形式の意味**: `Frame` の値は単位・範囲・語彙をゲームに依らず定義（損傷は 0〜1、路面は `Wetness`、車内設定は同じ調整に同じ id）。ゲームの尺度のままの値は `Control.value` と `Extras` だけ
- **問い合わせ面の一本化**: フロントエンドは `RaceApi` 経由でのみ状態を読む（`HttpClient` と `RaceState` が実装）
- **JSON 互換**: `report.rs` の型は HTTP と `-f json` の契約。フィールドの削除・意味変更は禁止
- **指示は権限の内側で**: ゲームへの指示（`vr_core::Command`）は `vr-server` の `Control` だけが送る。権限（`auto`・`ask`・`deny`、範囲、回数）を通ったものだけを送る。範囲はゲームが実際に受け取る値（`Controller::as_sent`、iRacing なら整数のリットルと kPa）にも当てる。実行も拒否も `control.json` の隣の `control-log.jsonl` に 1 行ずつ残し（サーバー経由でもその場の実行でも）、サーバーでは `control` イベントにもする。ゲームごとの変換は入力アダプタの `Controller`
- **推定の明示**: 推定値には根拠（`FuelBasis`・`GapMode`・`history`・`age_ms`）を付け、欠損は 0 で埋めず `None`
- **収集を止めない**: 収集スレッドは、コンソールやパイプへの書き込みもディスクへの書き出しも待たない（ログは専用スレッドが書き、溢れた行は捨てる。lake は書き出しスレッドが受け取った順に書き、切断時は書き終えてから再接続する）
- **共有メモリの整合性**: バッファ複製後に tick（AMS2 は書込番号）を再確認し、変化していれば破棄
- **ローカル限定**: HTTP は `127.0.0.1` のみ
- **スキルの正本**: `skills/race-engineer/`。配布は `vr skill install` のみ
- **依存の向き**: 上図以外の crate 間依存は禁止。新しい crate は規則と本文書の更新が必要

## 主要な処理フロー

### ライブ走行中の無線質問

```mermaid
sequenceDiagram
    participant G as iRacing
    participant C as コレクター
    participant S as RaceState
    participant H as HTTP
    participant V as vr brief
    participant A as エージェント
    loop 60 Hz
        G->>C: 新データ通知
        C->>C: ヘッダ → 変数表 → YAML（更新時のみ）→ バッファ複製
        C->>S: ingest(Frame)
        S->>S: ライン通過・ピット・フラッグ・順位を検出
    end
    A->>V: 実行
    V->>V: server.json から URL を取得し health を確認
    V->>H: GET /v1/brief
    H->>S: brief()
    S-->>H: Brief
    H-->>V: JSON
    V-->>A: テキスト（無線向け）
```

### 周回の確定

1. `laps_completed` の増加で保留ラップを作成（ピット・黄旗・燃料差分を確定）
2. 新しいラップタイムの公開で記録
3. タイムが変わらなければ 3 秒後に表示値で確定

レース中は自車の周回確定ごとに全車とのギャップを標本化し、推移を計算。

### サーバー不在時のフォールバック

```mermaid
sequenceDiagram
    participant V as vr brief
    participant D as server.json
    participant G as ゲーム
    V->>D: URL 取得
    alt サーバー応答あり
        V->>V: HTTP で問い合わせ
    else 応答なし
        V->>G: iRacing、AMS2 の順に共有メモリを開き<br/>セッション中のものから 1 フレーム読取
        alt セッション中
            V->>V: 新規 RaceState（oneshot, history=false）で回答
        else 未起動・セッション外
            V-->>V: 終了コード 3
        end
    end
```

`--game` / `--file` 指定時はサーバーを使わず、ソースを最後（または `--until`）まで流して回答。

## 横断的設計トピック

### 拡張方式

- **ゲーム追加**: `TelemetrySource` を実装する crate を作り、`crates/vr-cli/src/sources.rs` の `Game` に登録。未提供の値は `None`、可否は `Capabilities` で宣言
- **構造体の宣言**: 共有メモリ・UDP の構造体は [`vr_core::layout`](../crates/vr-core/src/layout.rs) に C の順で 1 回だけ書く。`#pragma pack` に従って位置を決め、パスで読み（`mWheels[2].mPressure`）、全項目をチャンネルに出し、テストの像を書く。Win32 の共有メモリは [`vr_core::shm`](../crates/vr-core/src/shm.rs) で読取専用に開く
- **MCP**: `vr mcp` は CLI の定義（clap）からツールを作り、呼び出しごとに `vr` 自身を実行する。コマンドを足せばそのままツールになり、答えは CLI と同じ（`RaceApi` 経由）

### ゲームが出さない値

解析が前提とする値をゲームが出さないときは、アダプタがゲームの値から補い、ゲームの名前のままの値は `Extras.channels` に残す。
AMS2 では、セッションの時刻・番号、ライン上の先頭との差、セクターの境目、燃料の消費、車輪の速さ、横の車がこれに当たる（[一覧](../crates/vr-ams2/docs/telemetry.md)）。
iRacing は自車の速さしか出さないので、他車の速さは周の位置（`CarIdxLapDistPct`）の 0.5 秒の進みから求める（[`motion`](../crates/vr-iracing/src/motion.rs)）。1 秒を超える欠落と秒速 150 m を超える移動（レッカー・リセット）で測り直す。
YAML の番号は、`ResultsPositions` の `Position` が 1 から、`ClassPosition` と `QualifyResultsInfo` の両方が 0 から。`Frame` ではどれも 1 から。ペースカーの後ろの列（`CarIdxPaceLine`・`CarIdxPaceRow`）は -1 が「並んでいない」なので 0 からとみなす。
他車のインシデント点はレース中には更新されない（結果が確定するまで 0）ため、読まない。
補った値もアダプタ内に閉じ、解析層はゲームを区別しない。

### 障害と再接続

- ライブソースの切断: `connected=false` にして 2 秒後に再接続
- ライブソースの無応答: 3 秒新しいデータが無ければ開き直す
- 有限ソース（再生・合成）: 終端で停止し、最終状態を提供し続ける
- 回復不能なエラー（`Unsupported` 等）: コレクター停止
- セッションの切替（番号・`uid` の変化、5 秒を超える時刻の逆行）: 記録を保存して履歴を破棄。iRacing は再スタートで番号を変えない
- Assetto Corsa は番号も経過時間も出さない。アダプタが種類・車・コースの変化で番号を、周回・距離の減少で `uid` を変え、走行中の実時間を足して時刻にする
- 停止時の SSE 接続待ち: 1 秒で打ち切り

### セッション YAML

iRacing はドライバー名等を引用符なしで出力するため、`: ` や `#` を含む値で YAML が壊れる。
自由記述キーの値を単引用符で囲み、汎用 `Value` から必要なフィールドだけを読む。
解析に失敗した更新は無視し、直前の情報を使う。

### 区間タイムと今の差

ゲームは他車の区間タイムを出さないため、全車の位置（`lap_dist_pct`）からコースの 100 か所とセクターの境目を通過した時刻を求める。

- セクターの境目: iRacing は `SplitTimeInfo`。AMS2 と Assetto Corsa はセクター番号が変わった位置を覚えて出す。無いゲームでは 3 等分（`basis: thirds`）
- 今の差（`live_s`）: 後ろの車が最後に通過した場所で、前の車が通過した時刻との差。公式の差（`gap_s`）はライン通過時の値なので、最大 1 周古い
- 走行順（`live_position`、`running_ahead` / `running_behind`）: 周回数と位置の順。公式の順位と違うときだけ前後の車を別に出す
- 失った場所（`losses`）: 直前の 1 周を 5% ごとに比べた差
- ワープ・1 秒を超えるデータの欠落・コース外への移動があった周は使わない。ピットを通った周はベストに数えない

### レーティング

[`rating`](../crates/vr-engine/src/rating.rs) は、ゲームが式を公開していない iRacing の SOF と iRating の増減を、コミュニティが導いた式（1600 / ln 2 を尺度にした指数の平均と、組ごとの勝つ確率）で求める。目安として `rating_change` と書く。

- 対象は自クラスで評価のある車（AI など 0 以下は除く）。全員がスタートしたとみなす
- 順位はクラス内の公式の順位。順位の無い車は後ろに並べる
- レースだけ。練習・予選では出さない

### このままの着順

[`forecast`](../crates/vr-engine/src/forecast.rs) は、直近 4 周の中央値（ピット・黄旗・2 秒以上遅い周を除く、2 周以上）を各車のペースとし、残り周回を掛けて、ゴールでの差と出会う周を求める。これから止まる分は数えない。

### コーナーごとの比較

`vr sessions corners` は、残した周の波形から、直前の周を自己ベストとコーナーごとに比べる。
鈴鹿とスパでは、[`tracks`](../crates/vr-engine/src/tracks.rs) のコーナー名と範囲（ラップの割合。実走の最低速度点とブレーキ点から決めた）で区切り、各コーナーを次のコーナーのブレーキまでとする。ほかのコースは速度の落ち込みでコーナーを見つける。`vr sectors` の失った・稼いだ場所にも同じ名前を付ける。ブレーキ開始・最低速度・アクセル・出口速度の差、ペダルの形（ブレーキの最大・踏み込みの距離・抜く距離・曲がり始めに残るブレーキ・平均の減速・空走、アクセルを踏み始める位置・全開までの距離・途中で戻した回数）、直近の周の中央値で「いつも失っている場所」、最高速と低・中・高速コーナーの最低速度の差（空力の損傷の手がかり）を出す。

### シフトと回転

ゲームは出力の曲線を出さない。[`gearing`](../crates/vr-engine/src/gearing.rs) が、そのセッションの直線（横 G 0.3 未満）の全開の区間から、ギアごと・5 km/h ごとの加速を周ごとの中央値で求める。
次のギアの加速が今のギアを上回る速度（加速の交点）を、シフトアップを試す目安にする。

- 交点とみなすのは、隣り合う速度の区間で差の向きが変わり、その幅が周ごとのばらつき（標準誤差）の 2 倍を超え、次の区間でも変わらないときだけ。どちらの区間も 2 周以上
- 同じ速度なら空気抵抗は両方のギアに同じだが、勾配・スリップストリーム・立ち上がりは場所で違う。周を混ぜた推定で、シフトにかかる時間も入っていない。無線では命令せず「引っ張って比べよう」と言い、言い切るのはベストの周のシフト回転と比べるときだけ
- リミッターは、強く加速していた直後に回転が 3 点以上平らになる「頭打ち」が 2 周以上で見えたときの回転。空気抵抗で伸びが止まる最高速は、ゆっくり平らになるので数えない
- シフトダウンの直後に回転がリミッターを 1 % 超えたものは、何速へ・周のどこ・何キロ・何回転かを出す

### 挙動の推定と変更案

ゲームはアンダー・オーバーを出さないため、ドライバーの操作と車の動きから推定する。

- **アンダー**: 限界付近（その速度で出た横 G の 6 割以上）で、0.25 秒に舵を 0.06 rad 以上足してもヨーレートが増えない時間
- **オーバー**: ヨーと逆に舵を当てている時間
- **空転・後輪ロック**: ギアごとのエンジン回転と車速の比が、基準から 6 % 以上ずれた時間
- 進入（制動中）・脱出（アクセル 3 割以上）・中間に分け、周回の 20 区間に集計
- 基準はそのセッションの走行から取り、2 周未満では提案しない

変更案は経験則で、その車にある項目だけを、根拠の数字と副作用を付けて示す。量は、ドライバーが回した最小の幅を 1 段とし、このセッションで同じ項目を変えたときの効果（1 段あたり何秒/周減ったか）から、行き過ぎの分を消す段数（3 段まで）にする。効果が無ければ 1 段、その向きで悪くなった記録があれば勧めない。採否は無線の会話でエージェントが決める。

### 作戦

[`strategy`](../crates/vr-engine/src/strategy.rs) が、そのレースの実測だけから計算する。規則のうち義務ピットは、ゲームが窓と消化済みかを出すときだけ扱い、未消化なら全ての案が窓の中で 1 回止まる（分の窓は今のペースで周に直す）。ほかの規則はエージェントが補う。

| 求めるもの     | 方法                                                                                                       |
| -------------- | ---------------------------------------------------------------------------------------------------------- |
| タイムの落ち   | スティント内の全ての周の組の傾きの中央値（Theil–Sen）。傾向より 1 % 以上遅い周を除き、自車と他車を重み付け |
| ピットロス     | 入る周と出る周の合計から、前後のペースで走った場合を引く。自車、同クラス、同じコースの過去の順に使う       |
| 止まる周の案   | 残り周・燃料・ストップ回数の動的計画法                                                                     |
| アンダーカット | 1〜4 周の間に新旧のタイヤで生まれる差を、`net` の差（同じ回数止まった後の差）と比べる                      |
| 戻る位置       | 今止まったときの順位。誰も止まっていなければ、案と同じ想定の損失（30 秒）で求め、`assumed_loss_s` に残す   |

- 周の確定・ピットの出入り・旗のたびに評価し、新しく成り立った助言だけを `strategy` イベントにする
- 案は、前に伝えたものが 1.5 秒以内なら据え置く
- 「この周ボックス」を伝えたら、その案を予定にする。同じ周のうちに、1.5 秒以内の案にも燃料の期限にもその周が無くなったら、`stay_out` で取りやめる
- ピットロードの入口は、車が走って入った位置（1 フレームの移動が周の 1% 未満）の中央値。コースが変わるまで覚える（`vr live` の `pit_entry`・`to_pit`）
- 合成レースでは、全ての周で止まってみた結果と比べて 1.5 秒以内の周を選ぶ（[`tests/strategy.rs`](../crates/vr-engine/tests/strategy.rs)）

### セットアップの分析

- 挙動の傾向を速度域（120・180 km/h）で分け、低速だけなら脚、高速だけなら羽根と車高を打ち手にする
- 四輪の実測は iRacing の `.ibt` にだけある。`vr serve` は、誰も車に乗っていない間に新しい `.ibt` を 60 Hz で読み、セッションに加える（[`inbox`](../crates/vr-cli/src/inbox.rs)）
- スライド（スリップ角 8° 以上）・コース外とその後 3 秒は除き、1 周あたりの値は周の中央値。1 回のスピンは傾向にならない
- 打ち手はその車のセットアップにある項目だけを挙げる
- 走行中の変更と、別のセットアップの走行は、前後の周・落ちの補正・傾向の差で比べる

### 性能

- 書込ロックはフレームごとに短時間、問い合わせは読込ロックのみ
- 記録は既定 10 Hz に間引き（1 フレーム数 KB〜十数 KB）
- ライブ値の履歴: `RaceState` がセッション時刻の 1/20 秒ごとに 120 秒分を保持（`/v1/live/history`、`vr live --last`、`now_history`）。最後の行は問い合わせた瞬間の値で、毎フレームは計算しない
- 保持上限: イベント 1000 件、周回記録は車ごとに 200 周、挙動は 100 周、車内設定の変更は 200 件

## 関連文書

| 文書                                                                                          | 内容                                                           |
| --------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| [development.md](development.md)                                                              | ビルド・テスト・カバレッジ・ミューテーションテスト・記録の扱い |
| [storage.md](storage.md)                                                                      | 走行データの保存形式と容量の根拠                               |
| [analysis.md](analysis.md)                                                                    | 保存済みセッションの解析（`vr-lab`）の考え方                   |
| [skills/race-engineer/references/commands.md](../skills/race-engineer/references/commands.md) | コマンド・JSON フィールド・HTTP エンドポイントの仕様           |
| [skills/race-engineer/SKILL.md](../skills/race-engineer/SKILL.md)                             | エージェントの手順と返答規範                                   |
| [crates/vr-radio/docs/architecture.md](../crates/vr-radio/docs/architecture.md)               | 音声無線のパイプライン・遅延・割り込み                         |
