# Forza が出すデータと対応

Forza Motorsport（2023）・Forza Motorsport 7・Forza Horizon 4/5/6 が UDP で出すテレメトリ（「Data Out」）と、`vr-forza` がそれぞれをどう扱うかの一覧。

## 出典

| 資料                                                                                                                                                    | 使った内容                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| [Forza Motorsport "Data Out" Documentation](https://support.forza.net/hc/en-us/articles/21742934024211-Forza-Motorsport-Data-Out-Documentation)（公式） | Sled・Dash・タイヤ摩耗・`TrackOrdinal` の並びと型、座標軸      |
| [Forza Horizon 6 "Data Out" Documentation](https://support.forza.net/hc/en-us/articles/51744149102611-Forza-Horizon-6-Data-Out-Documentation)（公式）   | Horizon の 12 バイトの名前、324 バイト、単位（m/s・W・秒など） |
| [Data Out feature in Forza Motorsport](https://forums.forza.net/t/data-out-feature-in-forza-motorsport/651333)（公式フォーラム）                        | タイヤ摩耗は 1 が 100 % 摩耗                                   |
| [geeooff/forza-data-web](https://github.com/geeooff/forza-data-web)                                                                                     | 形式ごとの長さ（232・311・324・331）と Horizon の追加領域      |
| [richstokes/Forza-data-tools](https://github.com/richstokes/Forza-data-tools)                                                                           | FH4 の配置（Dash が 12 バイト後ろ）                            |
| [0x20F/forza-telemetry](https://github.com/0x20F/forza-telemetry)                                                                                       | タイヤ温度は °F、4 形式の長さ                                  |

## 受け取り方

ゲームの設定で次のようにする。

| 設定                   | 値                                               |
| ---------------------- | ------------------------------------------------ |
| Data Out               | On                                               |
| Data Out IP Address    | `vr serve` を動かす PC。同じ PC なら `127.0.0.1` |
| Data Out IP Port       | 5300（`--host` と同じにする）                    |
| Data Out Packet Format | Dash（FM・FM7。Horizon は選べず常に Dash）       |

- 場所: FM は SETTINGS → GAMEPLAY & HUD → UDP RACE TELEMETRY、Horizon は SETTINGS → HUD AND GAMEPLAY
- ポートにゲームの既定値はない。5300 はコンパニオンアプリや解説で慣例的に使われる値で、`vr-forza` の既定値
- `vr` はアドレスで待ち受けるだけで、ゲームへは何も送らない。アドレスは `host[:port]`（`0.0.0.0:5301` など）
- コンソール・別の PC からは `--host 0.0.0.0` で待ち受け、ゲームの IP には `vr` の PC を指定

## 形式と対応

形式はパケットの長さで見分ける。どれもパック（詰め物なし）のリトルエンディアン。

| 長さ | 形式                                      | ゲーム          |
| ---- | ----------------------------------------- | --------------- |
| 232  | Sled（運動だけ）                          | FM7・FM（2023） |
| 311  | Sled + Dash                               | FM7             |
| 324  | Sled + Horizon の 12 バイト + Dash + 1    | FH4・FH5・FH6   |
| 323  | 同上で最後の 1 バイトなし                 | 初期の FH4      |
| 331  | Sled + Dash + タイヤ摩耗 + `TrackOrdinal` | FM（2023）      |

他の長さのパケットは捨てる。

## 正規化の方針

- 自車だけが届く。`Capabilities` は `multi_car`・`gaps`・`fuel`・`incidents`・`weather`・`flags` がすべて偽
- `IsRaceOn` が 0（メニュー・一時停止・停止中）のパケットは Frame にしない（`Poll::Idle`）
- `IsRaceOn` が 1 のパケットごとに Frame を 1 つ作る（60 Hz、Horizon はフレームレート）
- 最新のパケットの全項目をゲームの名前のまま `Extras.channels` に出す（`forza.Fuel` のように）
- `Extras.info` に `format`（`sled`・`dash`・`horizon dash`・`motorsport dash`）、`games`、`packetBytes`
- 車輪の並び FL・FR・RL・RR は Frame の LF・RF・LR・RR と同じ
- 0 を「該当なし」に使う項目（周回タイム・タイヤ温度・`RacePosition`・`EngineMaxRpm`）は `None`
- 自車は `idx` 0、番号 `"0"`、名前 `Player`
- `CarOrdinal` か `TrackOrdinal` が変わったとき、または `CurrentRaceTime` が戻って 1 秒未満になったとき（リスタート）に `session_num` を増やす。1 秒以上への戻り（巻き戻し）は同じセッション

## Sled

| 項目                                                                                                                                      | 単位・意味                    | Frame                                                    |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- | -------------------------------------------------------- |
| `IsRaceOn`                                                                                                                                | 1 走行中、0 メニュー・停止    | 0 なら Frame なし                                        |
| `TimestampMS`                                                                                                                             | ms（いずれ 0 に戻る）         | Sled では `time_s`（セッション開始から、桁あふれも追う） |
| `CurrentEngineRpm`                                                                                                                        | rpm                           | `rpm`・`CarExtra.rpm`                                    |
| `EngineMaxRpm`                                                                                                                            | rpm                           | `redline_rpm`                                            |
| `AccelerationX` / `AccelerationZ`                                                                                                         | m/s²、右 / 前                 | `lat_accel_mps2`（符号反転、左が正）/ `long_accel_mps2`  |
| `VelocityX` / `VelocityZ`                                                                                                                 | m/s、右 / 前                  | `velocity_y_mps`（符号反転）/ `velocity_x_mps`           |
| `AngularVelocityY`                                                                                                                        | rad/s（ヨー、右手系でない軸） | `yaw_rate_rps`（符号反転、左が正）                       |
| `VelocityX/Y/Z`                                                                                                                           | m/s                           | Sled だけ: 長さを `speed_mps`                            |
| `SuspensionTravelMeters*`                                                                                                                 | m                             | `Wheel.travel_m`                                         |
| `CarClass`                                                                                                                                | 0（D）〜7（X）                | `class_id`（クラス名はゲームで違うので出さない）         |
| その他（スリップ率・スリップ角・車輪回転・縁石・水たまり・`CarOrdinal`・`CarPerformanceIndex`・`DrivetrainType`・`NumCylinders`・姿勢角） | —                             | `Extras.channels` のみ                                   |

## Dash

| 項目                                                                              | 単位・意味         | Frame                                                           |
| --------------------------------------------------------------------------------- | ------------------ | --------------------------------------------------------------- |
| `Speed`                                                                           | m/s                | `speed_mps`・`CarExtra.speed_mps`                               |
| `TireTemp*`                                                                       | °F                 | `Tyre.temp_c` の中央・`Wheel.surface_c` の中央（℃ に直す）      |
| `Fuel`                                                                            | 0 空〜1 満タン     | `fuel_l` は `None`（タンク容量が届かない）。割合は `forza.Fuel` |
| `BestLap` / `LastLap`                                                             | 秒、0 は該当なし   | `best_lap_s` / `last_lap_s`                                     |
| `CurrentLap`                                                                      | 秒                 | `current_lap_s`                                                 |
| `CurrentRaceTime`                                                                 | 秒                 | `time_s`                                                        |
| `LapNumber`                                                                       | 完了周数           | `laps_completed`、`lap` は + 1                                  |
| `RacePosition`                                                                    | 順位、0 は該当なし | `position`                                                      |
| `Accel` / `Brake`                                                                 | 0〜255             | `throttle` / `brake`（÷ 255）                                   |
| `Clutch`                                                                          | 踏み込み 0〜255    | `clutch`（1 − ÷ 255、1 がつながった状態）                       |
| `Gear`                                                                            | 0 後退、1〜 前進   | `gear`（0 は −1、1〜10 はそのまま、他は `None`）                |
| その他（座標・出力・トルク・ブースト・走行距離・ハンドブレーキ・`Steer`・ライン） | —                  | `Extras.channels` のみ                                          |

## Horizon の 12 バイト

FH6 の公式の名前で読む（FH4/FH5 では文書がなく、先頭は `CarCategory` と呼ばれる）。

| 項目               | Frame                  |
| ------------------ | ---------------------- |
| `CarGroup`         | `Extras.channels` のみ |
| `SmashableVelDiff` | `Extras.channels` のみ |
| `SmashableMass`    | `Extras.channels` のみ |

## Forza Motorsport（2023）の追加分

| 項目           | 単位・意味         | Frame                                                           |
| -------------- | ------------------ | --------------------------------------------------------------- |
| `TireWear*`    | 0 新品〜1 完全摩耗 | `Tyre.tread` の中央（1 − 値、0〜1 に収める）。`tyres.live` は真 |
| `TrackOrdinal` | コースの ID        | `TrackInfo.name`（`track 860` のように）                        |

## 出していないもの

- 他車・差・旗・天候・セッション種別（`other`）・総周回数・コース長: 送られない
- `lap_dist_pct`: コース長が送られないため
- `fuel_l`・`fuel_capacity_l`・燃費: 燃料は割合だけでタンク容量が送られないため。割合は `forza.Fuel`
- `steering_rad`: `Steer` は −127〜127 の入力で、ハンドルの切れ角が送られないため
- `Wheel.speed_mps`: 車輪の回転（rad/s）だけでタイヤ半径が送られないため
- 車名・コース名: ID（`CarOrdinal`・`TrackOrdinal`）だけで、名前の表は持たない
- ピット: 送られない（`on_pit_road` は常に偽）

## 実機で確かめていないこと

| 項目               | 解釈                                                               |
| ------------------ | ------------------------------------------------------------------ |
| `TireTemp*`        | °F（公式の文書は単位を書いていない。各パーサの共通認識）           |
| `Gear` の 11 以上  | ニュートラルなど。文書にないので `None`                            |
| `AngularVelocityY` | 左手系（X 右・Y 上・Z 前）なので正は右回り                         |
| `CurrentRaceTime`  | リスタートで 0 付近に戻り、巻き戻しでは戻るが 1 秒未満にはならない |
