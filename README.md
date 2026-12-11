# vibe-racing

[![CI](https://github.com/r4ai/vibe-racing/actions/workflows/ci.yml/badge.svg)](https://github.com/r4ai/vibe-racing/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

走行中の無線の質問に、AI エージェントがレースエンジニアとして答える。
CLI `vr` がゲームのテレメトリを解析し、Claude Code / Codex 用スキルが答え方を決める。

```text
ドライバー: 前との差は？
エージェント: 前の Ito まで 0.6。毎周 0.4 詰めてる、次の周で射程内。
```

## 基本モデル

- **常駐コレクター**: `vr serve` が 60 Hz で読み続け、周回・燃費・ギャップ推移を蓄積
- **1 コマンド回答**: エージェントは原則 `vr brief` だけを実行
- **スキル**: 返答の長さ・丸め・推測禁止の規範
- **ゲーム非依存**: ゲーム固有の処理は入力アダプタに限定。対応は iRacing（Windows）、Automobilista 2（Windows）、Assetto Corsa（Windows、UDP なら他の PC から）、Assetto Corsa Competizione（Windows）、RaceRoom（Windows）、Le Mans Ultimate・rFactor 2（Windows）、F1 25・Forza Motorsport・Forza Horizon（UDP、コンソールも可）、Live for Speed（UDP・InSim、どの OS でも）、BeamNG.drive・DiRT Rally 2.0・DiRT Rally・DiRT 4（UDP、どの OS でも）

```mermaid
flowchart LR
    Driver["ドライバー"]
    Agent["Claude Code / Codex<br/>＋ race-engineer スキル"]
    Vr["vr"]
    Serve["vr serve<br/>（履歴を保持）"]
    Game["iRacing / AMS2 / Assetto Corsa / ACC / RaceRoom / LMU / rF2 / F1 25 / Forza / LFS"]

    Driver -->|質問| Agent
    Agent -->|返答| Driver
    Agent -->|vr brief 等| Vr
    Vr -->|問い合わせ| Serve
    Serve -->|テレメトリ| Game
    Vr -.->|serve 無し: 1 回読取| Game
```

## 主な機能

### レース状況

- 順位（総合・クラス内）、前後とのギャップと推移
- コース上の近くの車（周回遅れ・他クラスを区別）
- 直近・ベスト・平均ラップ
- 全車のセクタータイム、前の車との区間差、失っている場所
- ライン通過を待たない、今この瞬間の差と走行順
- フラッグ、残り周回・時間、インシデント

### 燃料

- 1 周燃費と残り周回
- ゴールまでの不足量と給油量（余裕込み）
- 履歴が無い間は瞬間燃費から推定（推定と明示）

### 作戦

- 自車と他車のラップから、タイヤの落ち方とピットロスを実測
- 止まる周の案と次点、入った場合の復帰位置、給油で届く周の範囲
- 前後の車とのアンダーカット・オーバーカットの得失、応じる期限

### 車とセットアップ

- タイヤ、損傷、水温・油温、ピット作業、OTS・P2P、車内設定（BB・TC など）と変更履歴
- ガレージのセットアップ全項目
- アンダー・オーバー・空転・ロックの傾向と場所、走行中に変えられる項目の提案
- 走行後の分析（`vr sessions analyse`）: 車輪ごとのロック・空転、車高、タイヤの温度分布、ダンパー、ガレージの打ち手、変更の結果
- ゲームが出す全変数（`vr channels`）とセッション情報（`vr info`）

### 過去のセッション

- `vr serve` が自動で保存（結果、全車のラップ、イベント、セットアップ、挙動）
- 解析アプリ `vr-studio` で閲覧（`cargo run --release -p vr-studio`）
  - 周の重ね描き: タイム差と任意のチャンネル、拡大・移動、4 輪は同じ目盛り
  - コースマップと、コーナーごとに失った時間とその理由（ブレーキ・最低速度・全開の地点）
  - ランシート、散布図（G-G・ブレーキと減速 G）、数式チャンネル、表示範囲の統計
  - AI ダッシュボード: 質問すると AI が答えのパネル（グラフ・表・走行ライン）を組み立てる（A2UI）
- 同じ解析を `vr lab` でエージェントからも使える
- `vr sessions` で一覧・詳細・比較・メモ・書き出し・削除
- iRacing の `.ibt` を、走り終えた後に自動で取り込み

### イベント

- フラッグ、順位変動、ピットイン・アウト、インシデント、周回、自己ベスト
- ファステストラップ、ペナルティ、トラックリミット、タイヤ・ブレーキの温度、摩耗、ピットウィンドウ、路面温度、レースの残り、周回遅れ・速いクラスの接近
- 燃料不足、損傷、路面の変化、車内設定の変更、作戦の助言
- 差分取得（`vr events --since`）とストリーム（`vr watch`）、条件が揃うまでの待機（`vr wait --event pit_stop_done`、`vr wait --when fuel<3`）

### 出力

- 簡潔なテキスト（既定）と JSON（`-f json`）
- 値を 1 つだけ（`--select ahead.gap_s`、HTTP は `?select=`）
- MCP サーバー（`vr mcp`）: 問い合わせのコマンドがすべてツールになる
- データの出所と鮮度（`live`・`oneshot`、`age_ms`）
- 終了コード: ゲーム未接続 `3`、対象無し `4`

### ゲームの操作

- ピット指示（給油・タイヤ交換と空気圧・コンパウンド・ファストリペア・ティアオフ・取り消し）、チャットマクロ、ゲームの記録（iRacing）
- 車内設定（ブレーキバランス・TC・ABS など）をドライバーのキー割り当てで目標値まで（Windows）
- capability 方式の権限（`control.json`: 即実行・了承が要る・禁止、範囲、回数の上限）。`vr serve --control-bypass` でレース中は了承なしに
- `vr control pit fuel 32` のように CLI・HTTP・MCP から

### 音声無線（`vr-radio`）

- 押している間だけ録音（画面のボタン、キーボード、ハンドルのボタン）
- 文字起こし → ACP でエージェントに質問 → 返答を文ごとに VOICEVOX で読み上げ
- 話すと読み上げを止め、言葉は必ずエージェントへ送信
- 順位・差・ラップ・区間・燃料などの決まった質問には、モデルを使わず即答。結論とやることだけを言う
- 毎秒 60 回の判定で、横の車・クリア・後ろから来る車を知らせるスポッター
- 「調べて」には裏の別セッションが分析（どこで失っているか、セットアップ、損傷、着順の見通し）。無線は止まらない
- モデル・考える量・速度を設定画面で選択
- 出来事（イエロー・順位・損傷・燃料など）ごとに自分から連絡。種類ごとに切替
- エージェントの利用枠を節約（呼ぶのは考えるときだけ、セッションは短く保つ）。枠を使い切っても定型の答えは継続
- 音量・話速・話者・自動連絡を、画面または走行中の無線で変更（「音量下げて」）
- 話しかけ方も言葉で変更（「ブレーキ中は話すな」「後ろが 1 秒切ったら教えて」「順位は言わなくていい」）
- 頼まれる前に裏で作戦を立て、変わったときと期限が近いときに提案
- 数字は無線の言い方で読み上げ（コンマ 1、1 分 55 秒ロクイチイチ）
- 起動すると `vr serve`・VOICEVOX・エージェントも自動で起動
- セットアップ・タイヤ・過去のレースなど、質問の話題に合うデータを先に渡して即答
- 8 秒たっても返答が無いときだけ「確認する、少し待って」と伝える（2 分に 1 回まで）。調べ物は「了解、調べる」と返し、裏で調べて答える
- 認識・初回応答・初回音声までの時間を表示

### 記録と再生

- NDJSON 記録（`vr record`、`vr serve --record`）
- 記録・合成レースへの同じ問い合わせ（`--file`、`--game synthetic`）

## クイックスタート

ソースからビルド。

| ツール                     | バージョン             | 補足                         |
| -------------------------- | ---------------------- | ---------------------------- |
| Rust                       | stable（1.88 以上）    | [rustup](https://rustup.rs/) |
| iRacing                    | 現行版                 | 実走時のみ。Windows 専用     |
| Automobilista 2            | 共有メモリ v14 以降    | 実走時のみ。Windows 専用     |
| Assetto Corsa              | 1.14 以上              | 実走時のみ                   |
| Assetto Corsa Competizione | 現行版                 | 実走時のみ。Windows 専用     |
| RaceRoom                   | 共有メモリ主版 3       | 実走時のみ。Windows 専用     |
| Le Mans Ultimate           | 現行版                 | 実走時のみ。Windows 専用     |
| rFactor 2                  | 共有メモリプラグイン   | 実走時のみ。Windows 専用     |
| F1 25                      | UDP 形式 2025          | 実走時のみ                   |
| Forza Motorsport・Horizon  | Data Out（Sled・Dash） | 実走時のみ                   |
| Live for Speed             | 0.7 以降（InSim 10）   | 実走時のみ                   |
| BeamNG.drive               | OutGauge               | 実走時のみ                   |
| DiRT Rally 2.0・DiRT 4     | UDP extradata 3        | 実走時のみ                   |
| Claude Code または Codex   | 現行版                 |                              |
| VOICEVOX                   | 0.25 以上              | 音声無線のみ                 |

### インストール

```powershell
cargo install --path crates/vr-cli
```

```powershell
vr skill install
```

ツールを呼ぶエージェントには MCP サーバーとして登録してもよい（例: Claude Code）。

```powershell
claude mcp add vibe-racing -- vr mcp
```

### ゲーム無しで試す

```powershell
vr serve --game synthetic --speed 10
```

```powershell
vr brief
```

### iRacing で使う

セッションに入り、走行中は `vr serve` を起動しておく（`vr-radio` を使うなら自動）。

```powershell
vr serve
```

あとはエージェントに「燃料あと何周？」などと聞く。
接続の確認は `vr doctor`。

### Assetto Corsa で使う

コースに出て `vr serve` を起動する（`--game` 無しなら iRacing・Automobilista 2・Assetto Corsa Competizione・Assetto Corsa・RaceRoom・Le Mans Ultimate・rFactor 2・F1 25・Forza・Live for Speed の順に、セッション中のものを探す）。

```powershell
vr serve --game ac
```

- 他の車の位置・周回は、CrewChief の Python アプリ（CrewChiefEx）をゲーム内で有効にしたときだけ分かる。無ければ自車のみ
- 別の PC や OS からは UDP で読む（自車と全車の周回完了のみ）: `vr serve --game ac-udp --host <ゲームの PC>`
- セッション後の `Documents\Assetto Corsa\out\race_out.json` は `vr info results` で読める
- 何がどう読めるかは [crates/vr-ac/docs/data.md](crates/vr-ac/docs/data.md)

### Automobilista 2 で使う

ゲームの Options → System → Shared Memory を「Project CARS 2」にする。
あとは iRacing と同じで、`vr serve` はセッション中のゲームを自動で選ぶ（`--game ams2` で固定）。
AMS2 は舵角・インシデント・セットアップを出さないため、挙動の傾向と変更案は使えない。
各項目の扱いは [crates/vr-ams2/docs/telemetry.md](crates/vr-ams2/docs/telemetry.md)。

### RaceRoom で使う

設定は要らない（ゲームが共有メモリを常に出す）。`vr serve` はセッション中のゲームを自動で選ぶ（`--game r3e` で固定）。
全車の位置・差・タイヤ・ピット・ペナルティ、自車の燃料・温度・損傷が読める。舵角・セットアップは出ない。
各項目の扱いは [crates/vr-r3e/docs/data.md](crates/vr-r3e/docs/data.md)。

### Assetto Corsa Competizione で使う

設定不要（ゲームが共有メモリを出す）。他車の順位・周回・区間・差は放送プロトコル（UDP）から読む。`Documents/Assetto Corsa Competizione/Config/broadcasting.json` の `updListenerPort`（既定 9000）と `connectionPassword` をそのまま使う。放送が使えなくても自車は読める。`--game acc` で固定。
各項目の扱いは [crates/vr-acc/docs/data.md](crates/vr-acc/docs/data.md)。

### Le Mans Ultimate・rFactor 2 で使う

Le Mans Ultimate は設定不要（ゲームが共有メモリを出す）。ピットメニューはゲームの REST API（`localhost:6397`）から読む。`--game lmu` で固定。
rFactor 2 は [rF2SharedMemoryMapPlugin](https://github.com/TheIronWolfModding/rF2SharedMemoryMapPlugin) を `Bin64/Plugins` に置き、`UserData/player/CustomPluginVariables.JSON` で有効にする。`--game rf2` で固定。
全車の位置・差・タイヤ・ピット・ペナルティ、自車の燃料・温度・損傷・電力が読める。各項目の扱いは [crates/vr-rf2/docs/data.md](crates/vr-rf2/docs/data.md)。

### F1 25 で使う

ゲームの Settings → Telemetry Settings で UDP Telemetry を On、UDP Format を 2025 にする（IP `127.0.0.1`、ポート 20777 のまま）。
あとは `vr serve` を起動する。パケットが届いていれば自動で選ばれる（`--game f1-25` で固定）。

- PS5・Xbox・別の PC からは、ゲームの IP にこの PC を指定して `vr serve --game f1-25 --host 0.0.0.0`
- `vr-radio` で使うときは、設定の起動コマンドを `vr serve --if-needed --game f1-25 --host 0.0.0.0` にする（同じ PC なら不要）
- 舵角を出さないため、挙動の傾向と変更案は使えない
- 何がどう読めるかは [crates/vr-f1/docs/data.md](crates/vr-f1/docs/data.md)

### Forza Motorsport・Forza Horizon で使う

ゲームの設定の HUD とゲームプレイ（Horizon）またはテレメトリ（Motorsport）で Data Out を On、IP を `127.0.0.1`、ポートを 5300 にする（ゲームに既定値は無く、5300 は慣例）。
あとは `vr serve` を起動する。パケットが届いていれば自動で選ばれる（`--game forza` で固定。ほかのポートは `--host 127.0.0.1:ポート`）。

- Xbox・別の PC からは、ゲームの IP にこの PC を指定して `vr serve --game forza --host 0.0.0.0`
- 送られるのは自車だけ。他車・差・フラッグ・燃料の量（割合のみ）・コース長は読めない
- 何がどう読めるかは [crates/vr-forza/docs/data.md](crates/vr-forza/docs/data.md)

### Live for Speed で使う

LFS の `cfg.txt` で OutGauge（ポート 30000）と OutSim（ポート 30001、`OutSim Opts 1ff`）の Mode を 1、IP を `127.0.0.1` にして LFS を起動し直し、チャットで `/insim 29999` と打つ。
あとは `vr serve` を起動する。パケットが届いていれば自動で選ばれる（`--game lfs` で固定）。

- 別の PC の LFS は、OutGauge と OutSim の IP をこの PC にして `vr serve --game lfs --host LFSのPC`（InSim のポートは `--host PC:ポート`）
- OutGauge だけでも自車は読める。InSim があると全車の周回・差・ピット・ペナルティ・旗・結果が加わる
- InSim だけでも自車のピット・ペナルティ・速度は読める（回転数やギアなどダッシュボードの値は OutGauge か OutSim から）
- 燃料は割合だけ（タンク容量が出ない）、タイヤの温度・空気圧・摩耗とコース長は読めない
- 何がどう読めるかは [crates/vr-lfs/docs/data.md](crates/vr-lfs/docs/data.md)

### BeamNG.drive で使う

Options → Other → Protocols で OutGauge UDP protocol を有効にし、IP を `127.0.0.1`、ポートを 4444 にする（OutSim も同じポートに送れば速度の向きが加わる）。
あとは `vr serve --game beamng` を起動する。ポート 4444 は他のツールも使うため、自動では選ばれない。

- 別の PC の BeamNG は、送り先をこの PC にして `vr serve --game beamng --host 0.0.0.0`（ポートは `--host 0.0.0.0:ポート`）
- 送られるのは自車のダッシュボードだけ。周回・順位・他車・車名・コースは読めない

### DiRT Rally 2.0 で使う

ゲームを一度起動したあと、`Documents/My Games/DiRT Rally 2.0/hardwaresettings/hardware_settings_config.xml` の `<udp>` を `<udp enabled="true" extradata="3" ip="127.0.0.1" port="20777" delay="1" />` にして、`vr serve --game dirt` を起動する（DiRT Rally・DiRT 4 も同じ）。ポート 20777 は F1 と同じため、自動では選ばれない。

- 送られるのは自車だけ。ステージの進み・計時・車輪の速さ・ブレーキ温度は読め、他車・ステージ名・燃料（DiRT Rally 2.0）は読めない
- 何がどう読めるかは [crates/vr-dirt/docs/data.md](crates/vr-dirt/docs/data.md)

### 声で聞く

[VOICEVOX](https://voicevox.hiroshiba.jp/) を導入し、[OpenRouter](https://openrouter.ai/) のキーを設定して起動する。
キーは作業ディレクトリの `.env`（`OPENROUTER_API_KEY=<key>`）でもよい。

```powershell
$env:OPENROUTER_API_KEY = "<key>"; cargo run --release -p vr-radio
```

- F9 を押している間に話す。別のキーやハンドルのボタンは、設定の「押して話す」で登録（どれを押しても同じ）
- 話者（試聴可）・エージェント（Claude Code / Codex）・文字起こしは設定で切り替え
- キー無しで使うなら、文字起こしを「Windows 標準」に（精度は低い）
- 常駐: 設定でトレイ常駐と Windows 起動時の開始を選択
- 画面無しの動作確認: `--ask "前との差は？"`
- 設定一覧: `vr-radio --help`

## 設定と連携

### スキルの配置先

| 対象        | 既定                             | `--project`                    |
| ----------- | -------------------------------- | ------------------------------ |
| Claude Code | `~/.claude/skills/race-engineer` | `.claude/skills/race-engineer` |
| Codex       | `~/.agents/skills/race-engineer` | `.agents/skills/race-engineer` |

片方だけなら `--target claude|codex`。
`vr` の更新後は `vr skill install` を再実行。

### サーバー

| 設定                     | 既定値                                   | 内容                           |
| ------------------------ | ---------------------------------------- | ------------------------------ |
| `vr serve --port`        | `47800`                                  | 待受ポート（`127.0.0.1` 限定） |
| `--server` / `VR_SERVER` | 自動検出                                 | 問い合わせ先 URL               |
| `VR_DISCOVERY`           | `%LOCALAPPDATA%\vibe-racing\server.json` | サーバー発見ファイル           |
| `VR_SESSIONS`            | `%LOCALAPPDATA%\vibe-racing\sessions`    | 過去のセッションの保存先       |

### コマンド

| コマンド                                | 内容                           |
| --------------------------------------- | ------------------------------ |
| `vr brief`                              | 無線回答用サマリ               |
| `vr gap [--car 23]`                     | 前後・指定車との差、近くの車   |
| `vr fuel`                               | 燃料と給油量                   |
| `vr strategy`                           | 作戦                           |
| `vr standings [--top N \| --around N]`  | 順位表                         |
| `vr laps [--car N] [--last N]`          | ラップ履歴                     |
| `vr car` / `vr setup` / `vr handling`   | 車の状態・セットアップ・挙動   |
| `vr sessions list`                      | 過去のセッション               |
| `vr sessions analyse`                   | セットアップの分析             |
| `vr channels [語]` / `vr info [パス]`   | ゲームの全データ               |
| `vr sectors [--car 23]`                 | セクタータイムと失った場所     |
| `vr say <話題>`                         | 決まった質問への結論           |
| `vr forecast`                           | このままの着順、いつ追いつくか |
| `vr sessions corners`                   | コーナーごとの損の原因         |
| `vr events [--since SEQ]` / `vr watch`  | イベント                       |
| `vr wait --event 種類` / `--when 値<数` | イベント・閾値まで待つ         |
| `vr live [--hz N]`                      | 刻々と変わる値                 |
| `vr record --out x.ndjson`              | 記録のみ                       |

詳細は [commands.md](skills/race-engineer/references/commands.md)。

## 構成とドキュメント

| 領域                                            | 内容                                      |
| ----------------------------------------------- | ----------------------------------------- |
| [`crates/`](crates)                             | Rust workspace（型・アダプタ・解析・CLI） |
| [`skills/race-engineer/`](skills/race-engineer) | スキルの正本（`vr` に埋め込み）           |
| [`docs/`](docs)                                 | 設計文書・開発ガイド                      |

| 文書                                                           | 内容                                 |
| -------------------------------------------------------------- | ------------------------------------ |
| [docs/architecture.md](docs/architecture.md)                   | 階層・依存・不変条件・処理フロー     |
| [docs/development.md](docs/development.md)                     | ビルド・テスト・品質計測             |
| [docs/crewchief-comparison.md](docs/crewchief-comparison.md)   | CrewChief との機能対応と足りないもの |
| [skills/race-engineer/SKILL.md](skills/race-engineer/SKILL.md) | エージェントの手順と返答規範         |

## ライセンス

MIT
