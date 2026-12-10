# Live for Speed が出すデータと対応

Live for Speed（LFS、0.7 以降）が出す 3 つの出力と、`vr-lfs` がそれぞれをどう扱うかの一覧。

- OutGauge（UDP）: 自車のダッシュボード
- OutSim（UDP）: 自車の動き。Opts を付けると車輪
- InSim（TCP）: 全車の周回・スプリット・ピット・ペナルティ・旗・セッション・結果

どれも省略できる。OutGauge だけでも動き、OutSim と InSim が来ると中身が増える。

BeamNG.drive も同じ配置の OutGauge と OutSim を送る（[docs.beamng.com/modding/protocols](https://docs.beamng.com/modding/protocols)）。
`--game beamng` は 1 つのポート（既定 4444）で両方を受け、InSim はない。BeamNG の OutGauge は `Time`・`PLID`・`OilPressure`・`Display1`・`Display2` が 0 か空で、`Car` は常に `beam` なので車名にしない。

配置の出典:

- InSim と OutGauge・OutSim（Opts なし）: LFS 同梱の `docs/InSim.txt`（InSim 10、LFS 0.8C）。
  [lfs.net/programmer/insim](https://www.lfs.net/programmer/insim) と、版 9 の写し
  [en.lfsmanual.net/wiki/InSim.txt](https://en.lfsmanual.net/wiki/InSim.txt)
- OutSim の Opts（`OutSimPack2`）: LFS 同梱の `docs/OutSimPack.txt`。公式の公開ページがないので、
  同じ配置を写した Rust クレート [`outsim` 0.1.1](https://crates.io/crates/outsim) で確かめた
- `Opts 1ff`: LFS 0.6V の更新履歴

## 受け取り方

LFS の `cfg.txt`（LFS のフォルダ）に次を書き、LFS を起動し直す。

| 設定             | 値                                                |
| ---------------- | ------------------------------------------------- |
| `OutGauge Mode`  | 1（運転中）か 2（運転中とリプレイ）               |
| `OutGauge IP`    | `vr serve` を動かす PC。同じ PC なら `127.0.0.1`  |
| `OutGauge Port`  | 30000（`OUTGAUGE_PORT`）                          |
| `OutGauge ID`    | 0 でも 1 以上でもよい                             |
| `OutSim Mode`    | 1 か 2                                            |
| `OutSim IP`      | OutGauge と同じ                                   |
| `OutSim Port`    | 30001（`OUTSIM_PORT`）                            |
| `OutSim Opts`    | `1ff`（車輪を含むすべて）。0 でも動くが車輪はない |
| `OutGauge Delay` | 1（100 分の 1 秒単位。小さいほど細かい）          |

InSim は LFS のチャットで `/insim 29999`（`INSIM_PORT`）と打って開く。マルチプレイのホストでは `cfg.txt` の `/insim` か専用サーバーの設定で開く。

- `vr-lfs` は `host:29999` へ TCP でつなぎ、`IS_ISI`（名前 `vibe-racing`、`ISF_MCI`、間隔 100 ms、InSim 10）を送る
- つないだら `TINY_SST`・`RST`・`NCN`・`NPL`・`REO`・`RES`・`GTM` で今の状態を尋ねる。以後は毎秒 `TINY_GTM` でレース時間を尋ねる
- `TINY_NONE`（keep alive）には `TINY_NONE` で答える
- 切れたら 5 秒ごとにつなぎ直す。InSim がなくても OutGauge と OutSim で動く
- `--host` が `127.0.0.1` などなら UDP もその番地で、それ以外なら全番地（`0.0.0.0`）で待ち受ける。別の PC の LFS は OutGauge と OutSim の IP をこの PC にする
- `--host` にポートを付けると InSim のポートになる（`192.168.1.5:29998`）

OutGauge のポートは必須、OutSim は他のアプリが使っていれば開かずに続ける。

## パケットと対応

| 出力     | パケット                        | 頻度                 | 対応                                                    |
| -------- | ------------------------------- | -------------------- | ------------------------------------------------------- |
| OutGauge | `OutGaugePack`（92・96 バイト） | `OutGauge Delay`     | 自車の計器。**届くたびに Frame**                        |
| OutSim   | `OutSimPack`（64・68 バイト）   | `OutSim Delay`       | 自車の動き。次の Frame で使う                           |
| OutSim   | `OutSimPack2`（`LFST`、Opts）   | 同上                 | 動き・入力・車輪。Opts が `1ff`・`1fd`・`ff`・`fd` のみ |
| InSim    | `IS_VER`                        | 接続時               | `Extras.info.insim.version`                             |
| InSim    | `IS_STA`                        | 変化時               | 状態（観ている車・走行中か・天候）                      |
| InSim    | `IS_RST`                        | スタート時           | 周回数・コース・ノード・スプリット・ピット義務          |
| InSim    | `IS_NCN`・`IS_CNL`・`IS_CPR`    | 接続・切断・改名     | 接続の名前                                              |
| InSim    | `IS_NPL`・`IS_PLP`・`IS_PLL`    | 参加・ガレージ・離脱 | 車の一覧                                                |
| InSim    | `IS_MCI`                        | 100 ms ごと          | 全車の位置・順位・速度。InSim だけのときは Frame        |
| InSim    | `IS_NLP`                        | 尋ねたとき           | 全車の位置・順位。InSim だけのときは Frame              |
| InSim    | `IS_LAP`・`IS_SPX`              | 線を越えたとき       | 周回・スプリット・差                                    |
| InSim    | `IS_PLA`・`IS_PIT`・`IS_PSF`    | ピット               | ピットレーン・停止・作業時間                            |
| InSim    | `IS_PEN`・`IS_FLG`・`IS_TOC`    | 発生時               | ペナルティ・旗・交代                                    |
| InSim    | `IS_FIN`・`IS_RES`・`IS_REO`    | 終了時・開始時       | 結果・グリッド                                          |
| InSim    | `IS_CRS`                        | リセット時           | `events` に残す                                         |
| InSim    | `SMALL_RTP`                     | `TINY_GTM` への答え  | レース時間                                              |
| InSim    | `TINY_REN`・`TINY_CLR`          | 終了時               | クールダウン・車の一覧を消す                            |

長さが合わない UDP パケットと、知らない InSim パケットは捨てる。InSim の大きさは `Size` × 4 バイト（InSim 9 以降）。

## 正規化の方針

- OutGauge と OutSim の全項目を LFS の名前のまま `Extras.channels` に出す（`og.Speed`、`os.Main.Heading`、`os.Wheels[0].VerticalLoad`）
- 車にある警告灯（`DashLights`）は `og.light.<名前>` に点灯中か（`ShowLights`）を出す
- `Extras.info.insim` に `version`・`state`（`IS_STA`）・`race_start`（`IS_RST`）・`connections`・`players`・`results`・直近 32 件の `events`
- 名前の色コード（`^1` など）と文字コード指定（`^L` など）を除き、`^v` → `|` などのエスケープを戻す
- 車の `idx` は PLID。InSim がないときは OutGauge の PLID（なければ 0）の 1 台だけ
- 自車は OutGauge の PLID、なければこの PC の人間（AI でも遠隔でもない参加者が 1 人のとき）、なければ観ている車（`ViewPLID`）
- OutGauge が 2 秒届かなければ使わない。InSim は OutGauge が 0.5 秒以上来ていないときだけ `IS_MCI` で Frame を作る
- 0 を未取得の意味で使う項目（タイム・温度・油圧）は `None`
- OutSim の車輪は RL・RR・FL・FR の順なので LF・RF・LR・RR に並べ替える

## セッション（`IS_STA`・`IS_RST`・`SMALL_RTP`）

| 項目                        | Frame                                                                                               |
| --------------------------- | --------------------------------------------------------------------------------------------------- |
| `RaceLaps` / `QualMins`     | `kind`: 周回 0・分 0 は `practice`、周回 0・分 1 以上は `qualify`、255 は `other`、他は `race`      |
| `RaceInProg`（`IS_STA`）    | 2（予選中）は `qualify`。0 以外で `ISS_GAME` が立っていればフェーズ `racing`                        |
| `RaceLaps` 1〜99・100〜190  | 決勝のみ `laps_total`（100〜190 は (値 − 100) × 10 + 100）。`laps_remaining` は先頭の完了周数を引く |
| `RaceLaps` 191〜238         | `time_total_s`（値 − 190 時間）。予選は `QualMins` × 60                                             |
| `SMALL_RTP`                 | `time_s`（ms ÷ 1000。答えの間は PC の時計で進める）。`time_remaining_s` は `time_total_s` から引く  |
| `IS_RST`（`ReqI` 0）        | 2 回目以降で `session_num` を増やし、各車の周回とタイムを消す。レース時間は 0 から                  |
| `Track`                     | `TrackInfo.name`（`BL` Blackwood など）と `config`（`BL1` の 1、`R` は逆走）                        |
| `Timing`・`Split1`〜`3`     | `& 0xc0` が 0x40（標準の計時）なら `TrackInfo.sectors`（線のノード位置 ÷ ノード数、`Finish` 起点）  |
| `Flags` の `HOSTF_MUST_PIT` | 自車の `PitState.mandatory_done`（ピット回数が 1 以上か）                                           |
| `Weather` / `Wind`          | `Extras.info.weather`。LFS に雨はないので `Weather.wetness` は `dry`、`precipitation` は 0          |
| `TINY_REN`                  | フェーズ `cool_down`                                                                                |
| `IS_FIN`（決勝）            | どれか 1 台が終えたらフェーズ `checkered`・旗 `checkered`                                           |

`time_s` は InSim がなければ OutGauge の `Time`、それもなければ OutSim の `Time`（ms ÷ 1000）。

## 全車（`IS_NPL`・`IS_MCI`・`IS_LAP`・`IS_SPX` など）

| 項目                                    | Frame                                                                                                    |
| --------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `PName` / `Plate` / `CName`（`IS_NPL`） | `driver` / `number`（空なら PLID）/ `car_name`                                                           |
| `Tyres`                                 | `CarExtra.tyre_compound`（`R2`、前後で違えば `R2 front, R3 rear`）。`IS_PIT` で更新                      |
| `CompCar.Position`                      | `position`・`class_position`（0 は `None`）                                                              |
| `CompCar.Lap`                           | `lap`。`laps_completed` は `IS_LAP` の `LapsDone` と `Lap` − 1 の大きい方                                |
| `CompCar.Node`                          | `lap_dist_pct`（`Finish` からのノード数 ÷ ノード数）                                                     |
| `CompCar.Speed`                         | `CarExtra.speed_mps`（32768 = 100 m/s）                                                                  |
| `CompCar.Info`                          | `CCI_OOB` は `off_track`、`CCI_RETIRED` は `retired`、`CCI_BLUE`・`CCI_YELLOW` は旗                      |
| `LTime`（`IS_LAP`）                     | `last_lap_s`。最小を `best_lap_s`・`best_lap_num`                                                        |
| `STime`（`IS_SPX`）                     | `CarExtra.sector_s`（前の線との差）、最小を `best_sector_s`。線を飛ばしたらその区間は `None`             |
| `ETime`（`IS_SPX`・`IS_LAP`）           | 決勝のみ `gap_to_leader_s`（下の「差」）                                                                 |
| `IS_PLA`                                | `Fact` 1〜4（入った・目的なし・DT・SG）で `on_pit_road`・`approaching_pits`、0 で抜ける                  |
| `IS_PIT` / `IS_PSF`                     | `in_pit_stall` の始まり / 終わり。ピット回数を数える                                                     |
| `IS_PLP`                                | ガレージ: `not_in_world`。次の `IS_NPL` で戻る                                                           |
| `IS_FLG`                                | `Flag` 1 は青旗、2 は黄旗の原因                                                                          |
| `IS_FIN` / `IS_RES` の `Confirm`        | `CONF_PENALTY_DT`・`SG`（未消化）・`CONF_DID_NOT_PIT` で `out_reason` `disqualified`。`BTime` もベストに |
| `IS_REO`                                | `CarExtra.grid_position`                                                                                 |

### 差

各車について、線（3 本のスプリットとコントロールライン）を越えたときの `ETime`（レース開始からの ms）を「周回 × 4 + 線の番号」ごとに覚える。
差は、その車が最後に越えた線で、先頭（順位 1）が同じ線を越えた時刻との差。
周回遅れも同じ線で比べるので、周回差の分を含む。
先頭はまだその線を越えていないことはないが、越えていなければ `None`。古い線は 400 本を超えたら捨てる。

## 自車（OutGauge・OutSim・InSim）

| 項目                                      | Frame                                                                                      |
| ----------------------------------------- | ------------------------------------------------------------------------------------------ |
| `Speed`（OutGauge）                       | `speed_mps`。なければ OutSim の `Vel` の大きさ                                             |
| `RPM` / `Gear`                            | `rpm` / `gear`（0 が後退、1 が中立なので 1 引く）。なければ OutSim の値（rad/s → rpm）     |
| `Throttle` / `Brake`                      | `throttle` / `brake`。なければ OutSim の `Inputs`                                          |
| `Clutch`                                  | `CarTelemetry.clutch` は 1 − ペダル（1 がつながっている）                                  |
| `EngTemp` / `OilTemp` / `OilPressure`     | `water_temp_c` / `oil_temp_c` / `oil_press_bar`（0 以下は `None`）                         |
| `DL_PITSPEED`・`DL_OILWARN`・`DL_ENGINE`  | `warnings` の `pit_limiter`・`oil_pressure`・`engine`（車にある灯のみ）                    |
| `DL_TC`・`DL_ABS` と `SetF`（`IS_NPL`）   | `tc_active`・`abs_active`: 灯が点き、セットアップで補助が有効                              |
| `Heading` と `Accel`・`Vel`（OutSim）     | 車の座標系に回して `long_accel_mps2`・`lat_accel_mps2`・`velocity_x_mps`・`velocity_y_mps` |
| `AngVel[2]`                               | `yaw_rate_rps`                                                                             |
| `Wheels[].VerticalLoad` / `SuspDeflect`   | `Wheel.load_n` / `travel_m`                                                                |
| `IS_PIT`・`IS_PSF`                        | `PitState.in_stall`・`service_active`                                                      |
| `IS_PEN` の `NewPen`                      | 1・2 は `planned` `drive through`、3・4 は `stop and go`。5・6 は `penalty_s` 30・45       |
| `ETime`（自車の最後のコントロールライン） | `current_lap_s`（レース時間からの差）                                                      |
| `IS_PLP`                                  | `on_track` が偽                                                                            |

OutSim の世界座標は X・Y が地面、Z が上。`Heading` 0 で +Y を向き、前は (−sin h, cos h)、左は (−cos h, −sin h)。

## 出していないもの

- 燃料（L）・タンク容量・消費率: OutGauge の `Fuel` は 0〜1 の割合で容量がない。割合は `og.Fuel` に出す。`fuel` の能力は偽
- 舵角とキャンバー: OutSim の `Inputs.InputSteer`・`Wheels[].XForce` などの符号の向きが文書にない。`os.*` に出す
- コース長: InSim が送らない
- 気温・路面温度・湿度・風速: LFS が送らない。風は 0〜2 の強さだけで `Extras.info.weather`
- インシデント・周回の推定タイム・時刻・セッションの `uid`・クラス
- タイヤの温度・空気圧・摩耗: OutSim と OutGauge にない
- 他車の入力・回転数・ギア: InSim にない

## 実機で確かめていないこと

| 項目                        | 解釈                                       |
| --------------------------- | ------------------------------------------ |
| OutSim の座標と `Heading`   | 上の向きで車の座標系に回す                 |
| `Wheels[].SuspDeflect`      | m（圧縮が正）                              |
| `Wheels[].VerticalLoad`     | N                                          |
| `DL_TC`・`DL_ABS`           | 補助が働いているときか切ってあるときに点く |
| `SMALL_RTP`                 | 一時停止中も進む PC の時計で補う           |
| `IS_RES` の `ResultNum` 255 | 結果に残さない（公式の文書で「結果なし」） |
