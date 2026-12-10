# F1 25 が出すデータと対応

F1 25（EA SPORTS、Codemasters）が UDP で出すテレメトリと、`vr-f1` がそれぞれをどう扱うかの一覧。
配置は公式の「Data Output from F1 25」（パケット形式 2025）による。
F1 24 以前（形式 2024 以前）は配置が違うので読まない。

## 受け取り方

ゲームの Settings → Telemetry Settings で次のようにする。

| 設定           | 値                                                     |
| -------------- | ------------------------------------------------------ |
| UDP Telemetry  | On                                                     |
| UDP Broadcast  | Off                                                    |
| UDP IP Address | `vr serve` を動かす PC。同じ PC なら `127.0.0.1`       |
| UDP Port       | 20777（`--host` と同じにする）                         |
| UDP Send Rate  | 20 Hz 以上                                             |
| UDP Format     | 2025                                                   |
| Your Telemetry | オンラインで他人に自車を見せるかの設定。自分には無関係 |

`vr` はアドレスで待ち受けるだけで、ゲームへは何も送らない。

- 同じ PC: `vr serve`（自動検出）か `vr serve --game f1-25`
- コンソール・別の PC: `vr serve --game f1-25 --host 0.0.0.0`。ゲームの IP には `vr` の PC を指定
- 他のアプリ（SimHub など）がポートを使っていると開けない。ゲームの転送機能か別のポートを使う

自動検出は `127.0.0.1:20777` を開き、0.1 秒以内にパケットが届いたときだけ F1 25 を選ぶ。

## パケットと対応

| ID  | パケット             | 頻度         | 対応                                                  |
| --- | -------------------- | ------------ | ----------------------------------------------------- |
| 0   | Motion               | 送信レート   | 非対応（世界座標と向き。解析に使う値は Motion Ex に） |
| 1   | Session              | 毎秒 2 回    | セッション・コース・天候・旗・ピット窓                |
| 2   | Lap Data             | 送信レート   | 全車の周回・順位・差・ピット。**届くたびに Frame**    |
| 3   | Event                | 発生時       | 旗とフェーズ、付随データの `events`                   |
| 4   | Participants         | 5 秒ごと     | 全車の名前・ゼッケン・チーム                          |
| 5   | Car Setups           | 毎秒 2 回    | 自車のセットアップ（`vr setup`）                      |
| 6   | Car Telemetry        | 送信レート   | 全車の速度・ギア、自車の入力・温度・空気圧            |
| 7   | Car Status           | 送信レート   | 燃料・車内設定・タイヤ・ERS・DRS                      |
| 8   | Final Classification | 終了時       | 非対応                                                |
| 9   | Lobby Info           | 毎秒 2 回    | 非対応（ロビーのみ）                                  |
| 10  | Car Damage           | 毎秒 10 回   | 摩耗・損傷                                            |
| 11  | Session History      | 1 台ずつ順に | 全車のベスト・セクター                                |
| 12  | Tyre Sets            | 1 台ずつ順に | 非対応                                                |
| 13  | Motion Ex            | 送信レート   | 自車の車輪（速度・荷重・キャンバー）                  |
| 14  | Time Trial           | 毎秒 1 回    | 非対応                                                |
| 15  | Lap Positions        | 毎秒 1 回    | 非対応                                                |

大きさが形式 2025 のものと違うパケットは捨てる。

## 正規化の方針

- 自車の各パケットの全項目を、ゲームの名前のまま `Extras.channels` に出す（`f1.status.fuelRemainingLaps` のように）
- `Extras.info` に `session`（Session パケット全体）、`participants`、直近 32 件の `events`、`gameVersion`
- 解析に使う値は `Frame` の SI 単位に直す。0 を未取得の意味で使う項目（タイム・温度・圧力）は `None`
- 車輪の配列は RL・RR・FL・FR の順なので、LF・RF・LR・RR に並べ替える
- `resultStatus` が 0（無効）・1（不参加）の枠は車にしない
- 観戦中（`playerCarIndex` が 255）は自車なし

## Session

| 項目                                                  | Frame                                                                                                      |
| ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `sessionType`                                         | 1〜4 `practice`、5〜14 `qualify`（スプリント予選を含む）<br/>15〜17 `race`、他 `other`                     |
| `trackId` / `trackLength`                             | `TrackInfo.name`（付録の名前）/ `length_m`                                                                 |
| `sector2LapDistanceStart` / `sector3LapDistanceStart` | `TrackInfo.sectors`（÷ 全長）                                                                              |
| `totalLaps`                                           | 決勝のみ `laps_total`。`laps_remaining` は先頭の完了周数を引く                                             |
| `sessionTimeLeft` / `sessionDuration`                 | `time_remaining_s` / `time_total_s`                                                                        |
| `timeOfDay`                                           | `time_of_day_s`（分 × 60）                                                                                 |
| `safetyCarStatus`                                     | 1 SC・2 VSC は旗 `caution`、3（フォーメーション）は `parade_laps`                                          |
| `numSafetyCarPeriods` + `numVirtualSafetyCarPeriods`  | `cautions`（その下で走った周数 `caution_laps` は送られない）                                               |
| `marshalZones[].zoneFlag`                             | どこかが 3 なら旗 `yellow`                                                                                 |
| `weather`                                             | 0〜2 `dry`、3 `lightly wet`、4 `very wet`、5 `extremely wet`<br/>空は `clear`・`partly cloudy`・`overcast` |
| `airTemperature` / `trackTemperature`                 | `Weather.air_temp_c` / `track_temp_c`                                                                      |
| `pitSpeedLimit`                                       | `PitState.speed_limit_mps`                                                                                 |
| `pitStopWindowIdealLap` / `pitStopWindowLatestLap`    | `PitState.window`（周）                                                                                    |
| `sessionUID`（ヘッダ）                                | 変わったら `session_num` を増やし、それまでのパケットを捨てる。`uid` は下位 63 ビット                      |
| `sessionTime`（ヘッダ）                               | `time_s`                                                                                                   |

## Lap Data（全車）

| 項目                                                 | Frame                                                                                      |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| `carPosition`                                        | `position`・`class_position`                                                               |
| `currentLapNum`                                      | `lap`、`laps_completed` は 1 引く                                                          |
| `lapDistance`                                        | `lap_dist_pct`（÷ 全長）。線を越える前の負の値は 1 周前に回す                              |
| `lastLapTimeInMS`                                    | `last_lap_s`                                                                               |
| `deltaToRaceLeader*`                                 | 決勝のみ `gap_to_leader_s`（分と ms を合わせる）。先頭は 0                                 |
| `pitStatus`                                          | 1 は `approaching_pits`、2 は `in_pit_stall`・`pit.service_active`。0 以外で `on_pit_road` |
| `driverStatus`                                       | 0（ガレージ）は `in_pit_stall`、自車は `on_track` が偽                                     |
| `currentLapInvalid`                                  | `CarExtra.lap_invalidated`                                                                 |
| `resultStatus`                                       | 4 以上（リタイア・失格など）で `CarExtra.retired`                                          |
| `currentLapTimeInMS`（自車）                         | `current_lap_s`                                                                            |
| `totalWarnings`（自車）                              | `incidents`                                                                                |
| `penalties`（自車）                                  | `penalty_s`                                                                                |
| `numUnservedDriveThroughPens` / `StopGoPens`（自車） | `PitState.planned`（`drive through` / `stop and go`）、`PitState.penalty`（種類と数）      |

## Session History（全車、1 台ずつ）

| 項目                                  | Frame                                 |
| ------------------------------------- | ------------------------------------- |
| `bestLapTimeLapNum` の周のタイム      | `best_lap_s`・`CarExtra.best_lap_num` |
| 走り終えた最後の周のセクター          | `CarExtra.sector_s`                   |
| `bestSector1〜3LapNum` の周のセクター | `CarExtra.best_sector_s`              |

## Participants・Car Telemetry・Car Status（全車）

| 項目                           | Frame                                                                            |
| ------------------------------ | -------------------------------------------------------------------------------- |
| `name` / `raceNumber`          | `driver` / `number`。無ければ `Car <枠>`・枠の番号                               |
| `teamId`                       | `team`・`car_name`（付録の名前）                                                 |
| `speed` / `gear` / `engineRPM` | `CarExtra.speed_mps`（km/h ÷ 3.6）/ `gear` / `rpm`                               |
| `surfaceType[4]`               | 3 輪以上が岩・砂利・泥・砂・芝・水なら `off_track`                               |
| `visualTyreCompound`           | `CarExtra.tyre_compound`（`soft`・`medium`・`hard`・`intermediate`・`wet` など） |
| `vehicleFIAFlags`              | 1 緑・2 青・3 黄を `CarExtra.flags`。自車の旗はセッションの旗にも                |

## 自車の詳細

| 項目                                             | 単位・意味      | Frame                                              |
| ------------------------------------------------ | --------------- | -------------------------------------------------- |
| `throttle` / `brake`                             | 0〜1            | `throttle` / `brake`                               |
| `clutch`                                         | 踏み込み 0〜100 | `clutch`（1 − ÷100、1 がつながった状態）           |
| `engineTemperature`                              | ℃               | `water_temp_c`                                     |
| `fuelInTank` / `fuelCapacity`                    | kg              | `fuel_l` / `fuel_capacity_l`（÷ 0.75 kg/L）        |
| `tyresSurfaceTemperature[4]`                     | ℃               | `Tyre.temp_c` の中央・`Wheel.surface_c` の中央     |
| `tyresInnerTemperature[4]`                       | ℃（カーカス）   | `Tyre.core_c`                                      |
| `tyresPressure[4]`                               | psi             | `Tyre.hot_kpa`・`Wheel.pressure_kpa`               |
| `brakesTemperature[4]`                           | ℃               | `Wheel.brake_temp_c`                               |
| `tyresWear[4]`（Car Damage）                     | 摩耗 %          | `Tyre.tread` の中央（1 − ÷100）。`tyres.live` は真 |
| `frontBrakeBias`                                 | %               | 車内設定 `brake_bias`                              |
| `tractionControl` / `antiLockBrakes`             | 0〜2 / 0〜1     | 車内設定 `traction_control` / `abs`                |
| `fuelMix` / `ersDeployMode`                      | 0〜3            | 車内設定 `fuel_mix` / `ers_mode`                   |
| `ersStoreEnergy`                                 | J               | `battery_pct`（÷ 4 MJ）                            |
| `drs` / `drsAllowed`                             | 0/1             | `drs_active` / `drs_available`                     |
| `pitLimiterStatus`                               | 0/1             | 警告 `pit_limiter`                                 |
| `engineBlown` / `engineSeized`                   | 0/1             | 警告 `engine`                                      |
| 前翼（左右の大きい方）/ `rearWingDamage`         | %               | `Damage.front` / `rear`                            |
| `floorDamage`・`diffuserDamage`・`sidepodDamage` | %               | `Damage.aero`（最大）                              |
| `engineDamage` / `brakesDamage[4]`               | %               | `Damage.engine` / `brakes`                         |
| `wheelSpeed[4]`（Motion Ex）                     | m/s             | `Wheel.speed_mps`                                  |
| `wheelVertForce[4]`（Motion Ex）                 | N               | `Wheel.load_n`                                     |
| `wheelCamber[4]`（Motion Ex）                    | rad             | `Wheel.camber_rad`                                 |

セットアップ（Car Setups の自車の枠）は `Setup.items` に `Aero/FrontWing` のような名前で出す。
オンラインで自車の設定が 0 のまま届くとき（`brakeBias` が 0）は出さない。

## Event

| コード                              | 扱い                                          |
| ----------------------------------- | --------------------------------------------- |
| `SSTA`                              | 旗とフェーズを初期化                          |
| `STLG` / `LGOT`                     | スタートの灯火中は `warmup`。消灯で `racing`  |
| `RDFL`                              | 旗 `red`。消灯（`LGOT`）・`SCAR` の再開で消す |
| `CHQF`                              | 旗 `checkered`、フェーズ `checkered`          |
| `SEND`                              | フェーズ `cool_down`                          |
| `PENA`・`FTLP`・`OVTK`・`COLL` など | 中身を読んで `events` に残す                  |
| `BUTN`・`SPTP`                      | 多すぎるので残さない                          |

## 出していないもの

- 舵角・ヨーレート・横加速度・車の座標系の速度: 公式の文書が向きと単位を書いていないため。挙動の傾向と変更案は使えない
- 燃料の消費率（L/h）と、周回の推定タイム
- 他車の燃料・損傷・タイヤ温度（オンラインでは「Your Telemetry」次第で 0）

## 実機で確かめていないこと

| 項目                | 解釈                        |
| ------------------- | --------------------------- |
| `wheelSpeed`        | m/s（車速と同じ尺度）       |
| `fuelInTank`        | kg（0.75 kg/L で L に直す） |
| `ersStoreEnergy`    | 満タンが 4 MJ               |
| `engineTemperature` | 冷却水温として扱う          |
