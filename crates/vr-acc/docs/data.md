# Assetto Corsa Competizione が出すデータと対応

Assetto Corsa Competizione（ACC、Kunos）が外へ出す全てのデータと、`vr-acc` がそれぞれをどう扱うかの一覧。
初代 Assetto Corsa は同じ名前の共有メモリを書くが構造が違う。`vr-ac` が扱う。

## 出力の経路

| 経路                  | 場所・方式                                                                       | 内容                                                 | 対応                                               |
| --------------------- | -------------------------------------------------------------------------------- | ---------------------------------------------------- | -------------------------------------------------- |
| 共有メモリ `physics`  | `Local\acpmf_physics`                                                            | 自車の物理（毎物理ステップ）                         | 全項目                                             |
| 共有メモリ `graphics` | `Local\acpmf_graphics`                                                           | 自車の周回・旗・ピット・天気、全車の座標             | 全項目                                             |
| 共有メモリ `static`   | `Local\acpmf_static`                                                             | 車・コース・補助設定（セッション中は固定）           | 全項目                                             |
| ブロードキャスト UDP  | `127.0.0.1:9000`（登録してから受信）                                             | 全車のエントリー・順位・周回・セクター・位置、出来事 | 受信の全メッセージ                                 |
| ブロードキャスト設定  | `Documents\Assetto Corsa Competizione\Config\broadcasting.json`                  | UDP のポート・接続パスワード・コマンドパスワード     | 起動時に読む                                       |
| ブロードキャスト命令  | 同じ UDP（`SetFocus`・`SetCamera`・`RequestInstantReplay`・`SetHudPage`）        | 中継のカメラ・HUD の操作                             | 非対応（読み取り専用のため送らない）               |
| セッション結果        | 専用サーバーの `results\*.json`                                                  | 終わったセッションの全車の周回・ペナルティ           | 非対応（サーバー側のファイル。手元の走行では無い） |
| セットアップ          | `Documents\Assetto Corsa Competizione\Setups\<車>\<コース>\*.json`               | 保存したセットアップ                                 | 非対応（どれを読み込んだか分からない）             |
| リプレイ              | `Documents\Assetto Corsa Competizione\Replay\Saved\*.rpy`                        | 独自のバイナリ                                       | 非対応（仕様非公開）                               |
| その他の設定          | `Documents\Assetto Corsa Competizione\Config\*.json`（`menuSettings.json` など） | メニュー・操作の設定                                 | 非対応（走行の値ではない）                         |

共有メモリの構造は公式の「ACC Shared Memory Documentation」（共有メモリ版 1.8.12 以降）、`#pragma pack(4)`、文字列は UTF-16 の固定長。
大きさは `physics` 800、`graphics` 1588、`static` 820 バイト。
ACC が書かない項目（文書で「Not shown in ACC」）も読むが、0 のままなので `None` に直すかチャンネルのみに出す。

## 正規化の方針

- 全てのページの全項目を、ゲームの名前のまま `Extras.channels` に出す（`physics.padLife`、`graphics.rainIntensityIn10min` のように）
- `static` ページは `Extras.info.static` に、ブロードキャストのエントリー・コース・最新の車・出来事は `Extras.info.broadcast` に丸ごと出す
- 解析に使う値は `Frame` の SI 単位に直す。下の表の「Frame」列
- ACC に無い値は `None`。0 を未取得の意味で使う項目（タイム・温度・圧力）は `None` に直す
- 自車は共有メモリ、他車はブロードキャストを主にする。ブロードキャストが無ければ他車は座標から周の位置だけ出す
- 座標系は左手系（x 右・y 上・z 前）として、左を正に直す

## 初代 Assetto Corsa との見分け

両方のゲームが `Local\acpmf_*` を書く。`static.smVersion` で見分ける（`is_acc`）。

| `smVersion`         | 判定                                 |
| ------------------- | ------------------------------------ |
| 1.8 以上            | ACC                                  |
| 1.7 以下            | 初代 AC。`open_live` は `NotRunning` |
| 空で `dryTyresName` | ACC（初代 AC に無い項目）            |
| その他              | 不明（開く）                         |

## 共有メモリ `physics`

| 項目                                                                 | 単位・意味                       | Frame                                                     |
| -------------------------------------------------------------------- | -------------------------------- | --------------------------------------------------------- |
| `packetId`                                                           | 更新ごとに増える                 | 新しいデータと書きかけの判定                              |
| `gas` / `brake`                                                      | 0〜1                             | `throttle` / `brake`                                      |
| `fuel`                                                               | L                                | `fuel_l`、差分から `fuel_use_lph`                         |
| `gear`                                                               | 0 後退・1 中立・2 が 1 速        | `gear`（-1 後退・0 中立）                                 |
| `rpms`                                                               | rpm                              | `rpm`                                                     |
| `steerAngle`                                                         | -1〜1 の入力（舵角の上限は無い） | チャンネルのみ。`steering_rad` は `None`                  |
| `speedKmh`                                                           | km/h                             | `speed_mps`                                               |
| `velocity[3]`                                                        | m/s、世界座標                    | チャンネルのみ                                            |
| `accG[3]`                                                            | G、車の座標（横・上・前）        | `lat_accel_mps2`（左を正）・`long_accel_mps2`             |
| `wheelSlip[4]` / `slipRatio[4]` / `slipAngle[4]`                     | 滑りの量・比・rad                | チャンネルのみ                                            |
| `wheelsPressure[4]`                                                  | psi                              | `Tyre.hot_kpa`・`Wheel.pressure_kpa`                      |
| `wheelAngularSpeed[4]`                                               | rad/s                            | チャンネルのみ（`tyreRadius` が無く速さにできない）       |
| `tyreCoreTemperature[4]`                                             | ℃                                | `Tyre.core_c`                                             |
| `tyreTemp[4]`                                                        | ℃                                | チャンネルのみ（芯の温度と同じ値）                        |
| `suspensionTravel[4]`                                                | m                                | `Wheel.travel_m`、差分から `Wheel.shock_mps`              |
| `tc` / `abs`                                                         | 滑り率の上限                     | チャンネルのみ（設定の段は `graphics.TC` / `ABS`）        |
| `tcinAction` / `absInAction`                                         | 0/1                              | `tc_active` / `abs_active`                                |
| `heading` / `pitch` / `roll`                                         | rad                              | チャンネルのみ                                            |
| `carDamage[5]`                                                       | 前・後・左・右・中央             | `Damage.front`〜`right`（250 で全損）、`aero` は 4 面の和 |
| `suspensionDamage[4]`                                                | 0〜1                             | `Damage.suspension`                                       |
| `pitLimiterOn`                                                       | 0/1                              | 警告 `pit_limiter`                                        |
| `ignitionOn` / `isEngineRunning` / `starterEngineOn`                 | 0/1                              | 点火中で止まっていれば警告 `stalled`                      |
| `autoShifterOn` / `isAIControlled`                                   | 0/1                              | チャンネルのみ                                            |
| `turboBoost`                                                         | bar                              | チャンネルのみ                                            |
| `airTemp` / `roadTemp`                                               | ℃                                | `Weather.air_temp_c` / `track_temp_c`                     |
| `localAngularVel[3]`                                                 | rad/s、車の座標                  | `yaw_rate_rps`（左を正）                                  |
| `localVelocity[3]`                                                   | m/s、車の座標                    | `velocity_x_mps`（前）・`velocity_y_mps`（左）            |
| `finalFF`                                                            | ハンドルの力、±1 で頭打ち        | `ffb`（絶対値）                                           |
| `brakeTemp[4]`                                                       | ℃                                | `Wheel.brake_temp_c`                                      |
| `clutch`                                                             | ペダル 0〜1（1 で踏み切り）      | `clutch`（1 − ペダル、1 で繋がる）                        |
| `brakeBias`                                                          | 0〜1、前の割合                   | 車内設定 `brake_bias`（%）                                |
| `waterTemp`                                                          | ℃                                | `water_temp_c`                                            |
| `brakePressure[4]`                                                   | 0〜1                             | チャンネルのみ                                            |
| `frontBrakeCompound` / `rearBrakeCompound`                           | パッドの種類（0 がパッド 1）     | チャンネルのみ                                            |
| `padLife[4]` / `discLife[4]`                                         | mm、残りの厚さ                   | チャンネルのみ（新品の厚さが車で違う）                    |
| `kerbVibration` / `slipVibrations` / `gVibrations` / `absVibrations` | 振動の強さ                       | チャンネルのみ                                            |
| `tyreContactPoint` / `Normal` / `Heading`                            | 世界座標のベクトル               | チャンネルのみ                                            |
| ACC が書かない項目                                                   | 0                                | チャンネルのみ（下の一覧）                                |

ACC が書かない項目: `wheelLoad`、`tyreWear`、`tyreDirtyLevel`、`camberRAD`、`drs`、`cgHeight`、`numberOfTyresOut`、`kersCharge`、`kersInput`、`rideHeight`、`ballast`、`airDensity`、`performanceMeter`、`engineBrake`、`ersRecoveryLevel`、`ersPowerLevel`、`ersHeatCharging`、`ersIsCharging`、`kersCurrentKJ`、`drsAvailable`、`drsEnabled`、`tyreTempI` / `M` / `O`、`P2PActivations`、`P2PStatus`、`currentMaxRpm`、`mz`、`fx`、`fy`。
`wheelLoad`・`camberRAD`・`rideHeight`・`tyreTempI` / `M` / `O` は 0 以外なら `Wheel` / `Tyre` に入れる（0 は `None`）。

## 共有メモリ `graphics`

| 項目                                                                                                         | 単位・意味                           | Frame                                                           |
| ------------------------------------------------------------------------------------------------------------ | ------------------------------------ | --------------------------------------------------------------- |
| `packetId`                                                                                                   | 更新ごとに増える                     | 新しいデータと書きかけの判定                                    |
| `status`                                                                                                     | 0 切・1 リプレイ・2 走行・3 一時停止 | 切は `Disconnected`、リプレイと一時停止は `Idle`                |
| `session`                                                                                                    | -1〜8                                | `SessionKind`（下表）                                           |
| `currentTime` / `lastTime` / `bestTime` / `split`                                                            | 表示用の文字列                       | チャンネルのみ                                                  |
| `completedLaps`                                                                                              | 周                                   | `laps_completed`、`lap` は +1                                   |
| `position`                                                                                                   | 1 から                               | `position`（ブロードキャストが無いとき）                        |
| `iCurrentTime` / `iLastTime` / `iBestTime`                                                                   | ms、0 や 2³¹−1 は無し                | `current_lap_s` / `last_lap_s` / `best_lap_s`                   |
| `sessionTimeLeft`                                                                                            | ms、負は無制限                       | `time_remaining_s`                                              |
| `distanceTraveled`                                                                                           | m                                    | やり直しの判定                                                  |
| `isInPit`                                                                                                    | 0/1、ピットに停止                    | `surface: in_pit_stall`・`pit.in_stall`                         |
| `isInPitLane`                                                                                                | 0/1                                  | `on_pit_road`・`surface: approaching_pits`                      |
| `currentSectorIndex`                                                                                         | 0 から                               | セクターの境目の位置を学習して `TrackInfo.sectors`              |
| `lastSectorTime` / `iSplit`                                                                                  | ms                                   | チャンネルのみ                                                  |
| `numberOfLaps`                                                                                               | 周                                   | `laps_total`・決勝の `laps_remaining`                           |
| `tyreCompound`                                                                                               | `dry_compound` など                  | `tyre_compound`（`static` のタイヤ名が無いとき）                |
| `normalizedCarPosition`                                                                                      | 0〜1                                 | `lap_dist_pct`                                                  |
| `activeCars` / `carID[60]` / `carCoordinates[60][3]`                                                         | 台数・車の番号・m（世界座標）        | 他車の一覧と、自車の走った線から他車の `lap_dist_pct`           |
| `playerCarID`                                                                                                | 車の番号                             | `player_car_idx`（ブロードキャストの `carIndex` と同じ）        |
| `penaltyTime`                                                                                                | s                                    | `penalty_s`                                                     |
| `flag`                                                                                                       | 0〜8                                 | 自車の `flags`（下表）                                          |
| `penalty`                                                                                                    | `PenaltyShortcut`（下表）            | 自車の `flags`・`pit.planned`                                   |
| `idealLineOn` / `isSetupMenuVisible`                                                                         | 0/1                                  | チャンネルのみ                                                  |
| `mainDisplayIndex` / `secondaryDisplayIndex`                                                                 | MFD のページ                         | チャンネルのみ                                                  |
| `mandatoryPitDone` / `missingMandatoryPits`                                                                  | 0/1・残りの回数（255 は義務無し）    | `pit.mandatory_done`（決勝で義務があるとき）                    |
| `windSpeed` / `windDirection`                                                                                | m/s・rad                             | `Weather.wind_mps` / `wind_dir_deg`（無風は向き無し）           |
| `TC` / `TCCut` / `ABS`                                                                                       | 段（0 は切）                         | 車内設定 `traction_control` / `traction_control2` / `abs`       |
| `EngineMap`                                                                                                  | 0 が 1 番                            | 車内設定 `engine_map`（+1）                                     |
| `fuelXLap` / `fuelEstimatedLaps` / `usedFuel`                                                                | L/周・周・L                          | チャンネルのみ（解析は燃料の履歴から求める）                    |
| `rainLights` / `flashingLights` / `lightsStage` / `wiperLV` / `directionLightsLeft` / `directionLightsRight` | 0/1・段                              | チャンネルのみ                                                  |
| `exhaustTemperature`                                                                                         | ℃                                    | チャンネルのみ                                                  |
| `driverStintTotalTimeLeft` / `driverStintTimeLeft`                                                           | ms                                   | チャンネルのみ                                                  |
| `rainTyres`                                                                                                  | 0/1                                  | `tyre_compound` にウェットのタイヤ名を使う                      |
| `sessionIndex`                                                                                               | 週末の何番目のセッション             | セッションの切り替わりの判定                                    |
| `deltaLapTime` / `estimatedLapTime`                                                                          | 表示用の文字列                       | チャンネルのみ                                                  |
| `iDeltaLapTime` / `isDeltaPositive`                                                                          | ms・0/1                              | `delta_to_best_s`（符号を付ける）                               |
| `iEstimatedLapTime`                                                                                          | ms                                   | チャンネルのみ                                                  |
| `isValidLap`                                                                                                 | 0/1                                  | 自車の `lap_invalidated`                                        |
| `trackStatus`                                                                                                | `GREEN` など                         | チャンネルのみ（`trackGripStatus` と同じ内容）                  |
| `Clock`                                                                                                      | s、その日の時刻                      | `time_of_day_s`                                                 |
| `GlobalYellow` / `1` / `2` / `3`                                                                             | 0/1、全体・セクターごとの黄          | セッションの `flags` に `yellow`                                |
| `GlobalWhite` / `GlobalGreen` / `GlobalChequered` / `GlobalRed`                                              | 0/1                                  | セッションの `flags` に `white` / `green` / `checkered` / `red` |
| `mfdTyreSet` / `currentTyreSet` / `strategyTyreSet`                                                          | タイヤのセット番号                   | チャンネルのみ                                                  |
| `mfdFuelToAdd`                                                                                               | L                                    | `pit.requested_fuel_l`                                          |
| `mfdTyrePressureLF` / `RF` / `LR` / `RR`                                                                     | psi                                  | `pit.requested_kpa`                                             |
| `trackGripStatus`                                                                                            | 0〜6（下表）                         | `Weather.wetness`・`rubber`                                     |
| `rainIntensity` / `rainIntensityIn10min` / `rainIntensityIn30min`                                            | 0 無し〜5 雷雨                       | `precipitation`（今、÷5）。10 分・30 分後はチャンネルのみ       |
| `gapAhead` / `gapBehind`                                                                                     | ms                                   | チャンネルのみ（差はアダプタがラインで測る）                    |
| `replayTimeMultiplier` / `surfaceGrip`                                                                       | ACC は書かない                       | チャンネルのみ                                                  |

| `session` | 意味                   | `SessionKind` |
| --------- | ---------------------- | ------------- |
| -1        | 不明（1 秒続けば採用） | `other`       |
| 0         | 練習                   | `practice`    |
| 1         | 予選                   | `qualify`     |
| 2         | 決勝                   | `race`        |
| 3         | ホットラップ           | `practice`    |
| 4         | タイムアタック         | `practice`    |
| 5 / 6     | ドリフト・ドラッグ     | `other`       |
| 7         | ホットスティント       | `practice`    |
| 8         | スーパーポール         | `qualify`     |

| `flag` | 意味                 | 自車の `Flag`   |
| ------ | -------------------- | --------------- |
| 0      | 無し                 | 無し            |
| 1      | 青                   | `blue`          |
| 2      | 黄                   | `yellow_waving` |
| 3      | 黒                   | `black`         |
| 4      | 白                   | `white`         |
| 5      | チェッカー           | `checkered`     |
| 6      | ペナルティ           | `black`         |
| 7      | 緑                   | `green`         |
| 8      | オレンジ（修理指示） | `repair`        |

セッションの `flags` は全体の旗と自車の旗を合わせる。決勝の走行中で黄・赤・チェッカーが無ければ `green` を足す。

| `penalty`    | 内容                                                       | Frame                                                   |
| ------------ | ---------------------------------------------------------- | ------------------------------------------------------- |
| 1〜6         | ショートカット: DT・SG 10/20/30 秒・失格・ベストラップ取消 | DT と SG は `black`・`pit.planned`、失格は `disqualify` |
| 7〜12        | ピットの速度違反（同じ順）                                 | 同上                                                    |
| 13           | 義務ピット無視で失格                                       | `disqualify`                                            |
| 14           | レース後のタイム加算                                       | `penalty_s` のみ                                        |
| 15〜18       | 失格（トローリング・ピット入口・出口・逆走）               | `disqualify`                                            |
| 19 / 20 / 21 | ドライバースティント: DT・失格・上限超過で失格             | `black`・`pit.planned` / `disqualify`                   |
| 30           | フライング（文書に無い、CrewChief の観測）                 | `black`・`pit.planned`                                  |

| `trackGripStatus` | 意味    | `wetness`       | `rubber` |
| ----------------- | ------- | --------------- | -------- |
| 0                 | Green   | `dry`           | 1/6      |
| 1                 | Fast    | `dry`           | 1/2      |
| 2                 | Optimum | `dry`           | 5/6      |
| 3                 | Greasy  | `mostly_dry`    | 無し     |
| 4                 | Damp    | `lightly_wet`   | 無し     |
| 5                 | Wet     | `very_wet`      | 無し     |
| 6                 | Flooded | `extremely_wet` | 無し     |

## 共有メモリ `static`

| 項目                                                                                                                                                   | Frame・用途                                        |
| ------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------- |
| `smVersion` / `acVersion`                                                                                                                              | 初代 AC との見分け、`info`                         |
| `numberOfSessions` / `numCars`                                                                                                                         | `info`                                             |
| `carModel`                                                                                                                                             | 自車の `car_name`（ブロードキャストが無いとき）    |
| `track`                                                                                                                                                | `TrackInfo.name`                                   |
| `playerName` / `playerSurname` / `playerNick`                                                                                                          | 自車の `driver`（名と姓、無ければ愛称）            |
| `sectorCount`                                                                                                                                          | セクターの数（境目の学習）                         |
| `maxRpm`                                                                                                                                               | `redline_rpm`                                      |
| `maxFuel`                                                                                                                                              | `fuel_capacity_l`                                  |
| `penaltiesEnabled` / `aidFuelRate` / `aidTireRate` / `aidMechanicalDamage` / `aidAllowTyreBlankets` / `aidStability` / `aidAutoClutch` / `aidAutoBlip` | `info`                                             |
| `PitWindowStart` / `PitWindowEnd`                                                                                                                      | `pit.window`（分。長さだけ使い、決勝の中央に置く） |
| `isOnline`                                                                                                                                             | `info`                                             |
| `dryTyresName` / `wetTyresName`                                                                                                                        | `tyre_compound`（`rainTyres` で選ぶ）              |
| ACC が書かない項目                                                                                                                                     | `info`                                             |

ACC が書かない項目: `maxTorque`、`maxPower`、`suspensionMaxTravel`、`tyreRadius`、`maxTurboBoost`、`hasDRS`、`hasERS`、`hasKERS`、`kersMaxJ`、`engineBrakeSettingsCount`、`ersPowerControllerCount`、`trackSPlineLength`、`trackConfiguration`、`ersMaxJ`、`isTimedRace`、`hasExtraLap`、`carSkin`、`reversedGridPositions`。
コースの長さはブロードキャストの `TrackData` から取る。

## ブロードキャスト UDP

ゲームが中継・オーバーレイ向けに出すプロトコル（版 4、リトルエンディアン、文字列は u16 の長さ + UTF-8）。
`broadcasting.json` の `updListenerPort`（0 は無効）と `connectionPassword` で登録する。ファイルが無ければ 9000 番と `asd`。
UTF-16（BOM 付き）で書かれている。

- 登録（`REGISTER_COMMAND_APPLICATION`）は 100 ms 間隔を求め、応答が無ければ 2 秒ごと、拒否されたら 10 秒ごとに送り直す
- 登録できたらエントリーリストとコースを求める。知らない車・ドライバー数の違う車が来たら求め直す（5 秒に 1 回まで）
- 5 秒何も届かなければ登録が切れたとみなす。閉じるときは登録を解く
- 届かなくても共有メモリだけで動く

| 受信メッセージ        | 項目                                                               | Frame                                                                           |
| --------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------------------- |
| `REGISTRATION_RESULT` | `connectionId` / 成否 / 読み取り専用 / エラー文                    | `info.broadcast`                                                                |
| `REALTIME_UPDATE`     | `eventIndex` / `sessionIndex`                                      | セッションの切り替わりの判定                                                    |
| 〃                    | `sessionType`                                                      | `SessionKind`（`session` が不明のとき。下表）                                   |
| 〃                    | `phase`                                                            | `SessionPhase`（下表）                                                          |
| 〃                    | `sessionTime` / `sessionEndTime`                                   | ms、経過と残り。経過の起点・`time_total_s`（和）                                |
| 〃                    | `timeOfDay`                                                        | `time_of_day_s`（`Clock` が無いとき）                                           |
| 〃                    | `ambientTemp` / `trackTemp`                                        | ℃。`air_temp_c` / `track_temp_c`（共有メモリが無いとき）                        |
| 〃                    | `clouds` / `rainLevel` / `wetness`                                 | 0〜1（0.1 刻み）。`skies` / `precipitation` / `wetness`（共有メモリが無いとき） |
| 〃                    | `focusedCarIndex` / カメラ / HUD / リプレイ / `bestSessionLap`     | `info.broadcast`                                                                |
| `REALTIME_CAR_UPDATE` | `carIndex`                                                         | `idx`                                                                           |
| 〃                    | `driverIndex` / `driverCount`                                      | 今のドライバー                                                                  |
| 〃                    | `gear`                                                             | `extra.gear`（-1 後退）                                                         |
| 〃                    | `worldPosX` / `Y` / `yaw`                                          | `info.broadcast`                                                                |
| 〃                    | `carLocation`（0 無し・1 コース・2 ピットレーン・3 入口・4 出口）  | `surface`（無しは `not_in_world`、ピットは `approaching_pits`）・`on_pit_road`  |
| 〃                    | `kmh`                                                              | `extra.speed_mps`、ラインを過ぎた時刻の補正                                     |
| 〃                    | `position` / `cupPosition` / `trackPosition`                       | `position`。クラス内順位は車種のクラスから数える                                |
| 〃                    | `splinePosition` / `laps`                                          | `lap_dist_pct` / `laps_completed`（ラインの前後でずれを揃える）                 |
| 〃                    | `delta`                                                            | 自車の `delta_to_session_best_s`                                                |
| 〃                    | `bestSessionLap` / `lastLap` / `currentLap`                        | `best_lap_s` / `last_lap_s`・`sector_s` / `lap_invalidated`                     |
| `ENTRY_LIST`          | 車の番号の一覧                                                     | 一覧に無い車を除く                                                              |
| `ENTRY_LIST_CAR`      | `carModelType`                                                     | `car_name` / `class_name` / `class_id`（車種表から）                            |
| 〃                    | `teamName` / `raceNumber`                                          | `team` / `number`                                                               |
| 〃                    | `cupCategory`（Pro / Pro-Am / Am / Silver / National）             | `info.broadcast`                                                                |
| 〃                    | ドライバーの名・姓・略称・`category`（Bronze〜Platinum）・国籍     | `driver`（名と姓）・`extra.license`（カテゴリー）                               |
| `TRACK_DATA`          | `trackName` / `trackId` / `trackMeters`                            | `TrackInfo.length_m`（m）                                                       |
| 〃                    | カメラセット / HUD ページ                                          | `info.broadcast`                                                                |
| `BROADCASTING_EVENT`  | 種類（ベストラップ・事故・ペナルティ・ゴールなど）/ 文 / 時刻 / 車 | `info.broadcast.events`（最新 32 件）                                           |

`Lap` の時刻とスプリットは ms、`i32::MAX` は無し。
10 秒届かない車は除き、共有メモリの座標の車で補う。

| `sessionType` | 意味                                                   | `SessionKind`                       |
| ------------- | ------------------------------------------------------ | ----------------------------------- |
| 0             | 練習                                                   | `practice`                          |
| 4 / 9         | 予選・スーパーポール                                   | `qualify`                           |
| 10            | 決勝                                                   | `race`                              |
| 11 / 12 / 13  | ホットラップ・スティント・ホットラップのスーパーポール | `practice` / `practice` / `qualify` |
| 14            | リプレイ                                               | `other`                             |

| `phase` | 意味               | `SessionPhase`                      |
| ------- | ------------------ | ----------------------------------- |
| 0       | 無し               | 共有メモリから推定                  |
| 1       | 開始               | `get_in_car`                        |
| 2       | フォーメーション前 | `warmup`                            |
| 3       | フォーメーション   | `parade_laps`                       |
| 4       | セッション前       | 決勝は `parade_laps`、他は `warmup` |
| 5       | セッション中       | `racing`                            |
| 6       | 終了               | `checkered`                         |
| 7 / 8   | 終了後・結果画面   | `cool_down`                         |

ブロードキャストの `phase` が無いときは、チェッカー旗で `checkered`、決勝のスタート前（0 周・周のタイム 0）は `warmup`、他は `racing`。

## セッションの扱い

- **経過時間**: ブロードキャストの `sessionTime` から始め、`status` が走行中で `packetId` が進む間の実時間を足す（1 回に 1 秒まで）。無ければ 0 から
- **番号**: `session`（種類）、車、コース、`sessionIndex`、ブロードキャストの `eventIndex` / `sessionIndex` が変わったら増やす
- **やり直し**: 周回数が減る、走行距離が 50 m 以上減る、時間制の残りが 5 秒以上増えたら `uid` を変える
- **差**: 各車がラインを越えた時刻を覚え、同じ周回数に最初に着いた車との差を `gap_to_leader_s` にする（決勝のみ）。ブロードキャストの車は `splinePosition × 長さ ÷ 速さ` だけ前に越えたとする
- **周回数と位置**: ブロードキャストは `laps` と `splinePosition` をラインの前後（0.9 / 0.1）で別々に進めるので、揃えてから出す
- **セクター**: 境目は `currentSectorIndex` が変わった位置を覚え、全部そろったら `TrackInfo.sectors`。各車の前の周のセクターは `lastLap.splits`、ベストは見た中の最小
- **座標だけの車**: 自車が走った線（10 m の升目）を覚え、他車の座標に最も近い点（12 m 以内）の位置を `lap_dist_pct` にする
- **書きかけ**: `physics` と `graphics` は写す前後で `packetId` が同じものだけ使う。60 Hz より速くは出さない

## 実機で確かめていないこと

公式の文書が単位や向きを書いていない、または文書と実際が違うと言われる項目は、次の解釈で正規化している。チャンネルには元の値が残る。

| 項目                                         | 解釈                                                                 |
| -------------------------------------------- | -------------------------------------------------------------------- |
| `smVersion`                                  | ACC は 1.8 以上、初代 AC は 1.7 以下                                 |
| `accG` / `localVelocity` / `localAngularVel` | 左手系（x 右・y 上・z 前）                                           |
| `clutch`                                     | ペダルの踏み込み（1 で切れる）                                       |
| `carDamage`                                  | 4 面の和 250 で全損（CrewChief の読み方）                            |
| `windSpeed` / `windDirection`                | m/s・rad（文書の通り）                                               |
| `brakeBias`                                  | 前の割合。MFD の表示とは車ごとのずれがある                           |
| `EngineMap`                                  | 0 が 1 番                                                            |
| `PitWindowStart` / `PitWindowEnd`            | 長さは正しいが位置は違う（CrewChief の読み方）                       |
| `trackGripStatus` の 5（Wet）                | `very_wet`                                                           |
| `fuelXLap` / `gapAhead` / `gapBehind`        | 1.8.12 以降の版の末尾の項目。古い版では 0                            |
| ブロードキャストの車種表                     | `carModelType` 0〜86 を CrewChief と公式の一覧から。未知はクラス無し |
