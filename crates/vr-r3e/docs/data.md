# RaceRoom が出すデータと対応

RaceRoom Racing Experience（R3E、KW Studios）が外へ出す全てのデータと、`vr-r3e` がそれぞれをどう扱うかの一覧。

## 出力の経路

| 経路                   | 場所・方式                                                       | 内容                                  | 対応                                    |
| ---------------------- | ---------------------------------------------------------------- | ------------------------------------- | --------------------------------------- |
| 共有メモリ             | `$R3E`（ゲームが常に作る）                                       | 自車の詳細と全車（`DriverData[128]`） | 全項目（`--game r3e`）                  |
| ユーザーデータ         | `Documents\My Games\SimBin\RaceRoom Racing Experience\UserData\` | 設定・セットアップ・操作割り当て      | 非対応（形式非公開。走行中の値は無い）  |
| リプレイ               | ゲーム内の保存                                                   | 独自のバイナリ                        | 非対応（仕様非公開）                    |
| レーティングの一覧     | RaceRoom の Web（CrewChief が取得する JSON）                     | 全ユーザーのレーティング・評判        | 非対応（同じ値が `DriverInfo` にある）  |
| 車・コースの名前の一覧 | RaceRoom の Web・抽出データ（`r3e-data.json` 等）                | `ClassId`・`ModelId` 等と名前の対応   | 非対応（ゲームの外のファイル。id のみ） |
| 専用サーバーの結果     | 専用サーバーの出力                                               | マルチプレイの結果                    | 非対応（サーバーを運営する側の機能）    |

UDP の出力は無い。共有メモリの構造は公式の `r3e.h`（`sector3studios/r3e-api`）、CrewChief の `RaceRoomData.cs` が同じものを写す。
主版 3・副版 5、`#pragma pack(push, 1)`（隙間なし）、文字列は UTF-8 の固定長 64 バイト。全体 43,996 バイト。

## 正規化の方針

- 全項目をゲームの名前のまま `Extras.channels` に出す（`FuelLeft`、`TireTemp.FrontLeft.CurrentTemp.Left` のように入れ子は `.` でつなぐ）
- 予備の `Unused*`・`EventUnused*` は出さない
- `DriverData` は自車を `DriverData[i].*` で、全車を項目ごとの配列 `DriverData[*].*`（順位順）で出す
- 解析に使う値は `Frame` の SI 単位に直す。下の表の「Frame」列
- R3E はほぼ全項目で `-1` を「無い」の意味で使う。これは `None` に直し、0 では埋めない。例外は下表に書く
- 車の `idx` は `DriverInfo.SlotId`（順位が変わっても変わらない）。無ければ配列の位置
- 自車は `VehicleInfo.SlotId` が同じ車。無ければ `PlayerName`、次に `UserId` で探す

## 版と構造の確認

| 項目                            | 扱い                                                                                         |
| ------------------------------- | -------------------------------------------------------------------------------------------- |
| `VersionMajor` / `VersionMinor` | 主版 0 は「まだ書かれていない」で切断扱い。3 以外は `Unsupported`。副版は `info.version`     |
| `AllDriversOffset`              | `NumCars` の位置。この表の位置（2008）と違えば上の項目の並びが違うので `Unsupported`         |
| `DriverDataSize`                | 1 台の大きさ。車はこの間隔で読み、この表より短い版では後ろの項目が `None`                    |
| `Player.GameSimulationTicks`    | 1/400 s の物理の刻み。複製の前後で比べ、変わっていれば破棄。変わらない間は新しい値を出さない |

## ゲームの状態

| 項目                 | 意味                                 | Frame                                      |
| -------------------- | ------------------------------------ | ------------------------------------------ |
| `GameMode`           | 練習・シングル・マルチ等             | `info.game_mode`                           |
| `GamePaused`         | 一時停止                             | チャンネルのみ（停止中は刻みが進まず待機） |
| `GameInMenus`        | メニュー表示中                       | `on_track: false`                          |
| `GameInReplay`       | リプレイ                             | 1 なら切断扱い                             |
| `GameUsingVr`        | VR                                   | チャンネルのみ                             |
| `GamePlayerInGarage` | ガレージ                             | `on_track: false`                          |
| `ControlType`        | 0 本人・1 AI・2 リモート・3 リプレイ | 3 は切断扱い。0・1 だけ `on_track`         |

## 自車の物理 `Player`

| 項目                                                                              | 単位・意味                    | Frame                                            |
| --------------------------------------------------------------------------------- | ----------------------------- | ------------------------------------------------ |
| `UserId`                                                                          | RaceRoom のユーザー           | チャンネルのみ                                   |
| `GameSimulationTicks`                                                             | 1/400 s                       | `tick`、新しい値の判定                           |
| `GameSimulationTime`                                                              | s                             | `session.time_s`。0 以下はセッション外で切断扱い |
| `Position` / `Velocity` / `Acceleration`                                          | 世界座標、m・m/s・m/s²        | チャンネルのみ                                   |
| `LocalVelocity`                                                                   | m/s、車の座標（+X 左・+Z 後） | `velocity_x_mps`（−Z）・`velocity_y_mps`（X）    |
| `LocalAcceleration`                                                               | m/s²、車の座標                | `lat_accel_mps2`（X）・`long_accel_mps2`（−Z）   |
| `LocalAngularVelocity`                                                            | rad/s、車の座標（+Y 上）      | `yaw_rate_rps`（Y、左回りが正）                  |
| `Orientation` / `Rotation` / `AngularAcceleration` / `AngularVelocity`            | rad 等                        | チャンネルのみ                                   |
| `LocalGforce`                                                                     | G                             | チャンネルのみ                                   |
| `SteeringForce` / `SteeringForcePercentage`                                       | ハンドルの力                  | チャンネルのみ                                   |
| `EngineTorque` / `CurrentDownforce`                                               | N·m・N                        | チャンネルのみ                                   |
| `Voltage` / `ErsLevel` / `PowerMguH` / `PowerMguK` / `TorqueMguK`                 | ヘッダは「未使用」            | チャンネルのみ                                   |
| `SuspensionDeflection[4]` / `SuspensionVelocity[4]`                               | m・m/s                        | `Wheel.travel_m` / `Wheel.shock_mps`             |
| `Camber[4]` / `RideHeight[4]`                                                     | rad・m                        | `Wheel.camber_rad` / `Wheel.ride_height_m`       |
| `FrontWingHeight` / `FrontRollAngle` / `RearRollAngle` / `ThirdSpringSuspension*` | m・rad・m/s                   | チャンネルのみ                                   |

## コースとセッション

| 項目                                           | 単位・意味                               | Frame                                                             |
| ---------------------------------------------- | ---------------------------------------- | ----------------------------------------------------------------- |
| `TrackName` / `LayoutName`                     | 文字列                                   | `track.name` / `track.config`                                     |
| `TrackId` / `LayoutId`                         | id                                       | セッションの判定、`info`                                          |
| `LayoutLength`                                 | m                                        | `track.length_m`                                                  |
| `SectorStartFactors`                           | 周の割合（0・S2・S3）                    | `track.sectors`（0 から増える 3 つのときだけ）                    |
| `RaceSessionLaps` / `RaceSessionMinutes`       | 決勝 1〜3 の周回・分                     | `info`                                                            |
| `EventIndex` / `SessionIteration`              | 大会の番号・同じ種類の何回目（1 から）   | セッションの判定、`info`                                          |
| `SessionType`                                  | 0 練習・1 予選・2 決勝・3 ウォームアップ | `kind`（`practice`・`qualify`・`race`・`warmup`）                 |
| `SessionLengthFormat`                          | 0 時間・1 周回・2 時間＋1 周             | ピットウィンドウの単位、`info`                                    |
| `SessionPitSpeedLimit`                         | m/s                                      | `pit.speed_limit_mps`                                             |
| `SessionPhase`                                 | 1 ガレージ〜7 終了                       | `phase`（下表）                                                   |
| `StartLights`                                  | 0 消灯・1〜5 赤・6 緑                    | 旗 `start_ready`（カウントダウン中の 0）・`start_set`・`start_go` |
| `TireWearActive` / `FuelUseActive`             | 倍率（0 無効）                           | `info`                                                            |
| `NumberOfLaps`                                 | 周回制の周回数                           | `laps_total`、`laps_remaining`（先頭の完了周を引く）              |
| `SessionTimeDuration` / `SessionTimeRemaining` | s                                        | `time_total_s` / `time_remaining_s`                               |
| `MaxIncidentPoints`                            | 失格になる点数                           | `incident_limit`（0 以下は無し）                                  |

| `SessionPhase` | 意味             | `phase`       |
| -------------- | ---------------- | ------------- |
| 1              | ガレージ         | `get_in_car`  |
| 2              | グリッドウォーク | `warmup`      |
| 3              | フォーメーション | `parade_laps` |
| 4              | カウントダウン   | `warmup`      |
| 5              | 走行中           | `racing`      |
| 6              | チェッカー       | `checkered`   |
| 7              | 終了             | `cool_down`   |

## ピット

| 項目                                         | 単位・意味                                          | Frame                                                                      |
| -------------------------------------------- | --------------------------------------------------- | -------------------------------------------------------------------------- |
| `PitWindowStatus`                            | 0 無効・1 閉・2 開・3 作業中・4 済                  | `pit.open`（1 で閉、2〜4 で開）、`mandatory_done` の代わり                 |
| `PitWindowStart` / `PitWindowEnd`            | 時間制は分、他は周                                  | `pit.window`（`SessionLengthFormat` で単位を決める。0 無効の間は無し）     |
| `InPitlane`                                  | 0/1                                                 | チャンネルのみ（自車も `DriverData` の値を使う）                           |
| `PitMenuSelection`                           | 選択中の項目                                        | チャンネルのみ                                                             |
| `PitMenuState.*`                             | 1 が作業の指定                                      | `pit.requested`（下表）                                                    |
| `PitState`                                   | 1 要求・2 進入・3 停止・4 退出                      | `in_stall`（3）、`planned: player requested`（1）、`surface: in_pit_stall` |
| `PitAction`                                  | 作業のビット（2 ペナルティ・8 給油・16/32 タイヤ…） | `service_active`（停止中で 0 より大）                                      |
| `PitTotalDuration` / `PitElapsedTime`        | s                                                   | チャンネルのみ                                                             |
| `NumPitstopsPerformed`                       | 回                                                  | チャンネルのみ（解析はピットレーンの出入りから数える）                     |
| `PitMinDurationTotal` / `PitMinDurationLeft` | s、義務ストップの最短時間                           | チャンネルのみ                                                             |

| `PitMenuState`                               | `requested`              |
| -------------------------------------------- | ------------------------ |
| `Penalty`                                    | `penalty`                |
| `Driverchange`                               | `driver change`          |
| `Fuel`                                       | `fuel`                   |
| `FrontTires`                                 | `lf tyre`・`rf tyre`     |
| `RearTires`                                  | `lr tyre`・`rr tyre`     |
| `Body`                                       | `body repair`            |
| `FrontWing`                                  | `front wing`             |
| `RearWing`                                   | `rear wing`              |
| `Suspension`                                 | `suspension repair`      |
| `Preset` / `RequestPit` / `CancelPitRequest` | チャンネルのみ（ボタン） |

`pit.planned` はペナルティ（下）、要求、義務ストップ（ウィンドウが開いて未消化）の順。

## 旗とペナルティ

自車への旗は `Flags`、車ごとの旗は `DriverData` から作る。`session.flags` は自車の旗と全体の旗の和。

| 項目                                                     | 意味                                         | Frame                                              |
| -------------------------------------------------------- | -------------------------------------------- | -------------------------------------------------- |
| `Flags.Yellow`                                           | 自車の近くの黄旗                             | `yellow`・`yellow_waving`                          |
| `Flags.SectorYellow.Sector1〜3`                          | セクターごとの黄旗                           | `yellow`                                           |
| `Flags.YellowCausedIt`                                   | 自車が原因                                   | チャンネルのみ                                     |
| `Flags.YellowOvertake`                                   | 前の車を抜いてよいか                         | チャンネルのみ                                     |
| `Flags.YellowPositionsGained`                            | 黄旗中に不正に上げた順位                     | チャンネルのみ                                     |
| `Flags.ClosestYellowDistanceIntoTrack`                   | m、最寄りの黄旗の位置                        | チャンネルのみ                                     |
| `Flags.Blue` / `Black` / `Green` / `Checkered` / `White` | 1 で表示                                     | `blue` / `black` / `green` / `checkered` / `white` |
| `Flags.BlackAndWhite`                                    | 1・2 青旗の警告、3 逆走、4 ショートカット    | `black_white`（理由はチャンネル）                  |
| `SessionPhase` 6                                         | チェッカー                                   | `checkered`                                        |
| `Penalties.*`（自車・各車）                              | s、-1 で無し。ドライブスルーは 0 で有り      | 下表                                               |
| `NumPenalties` / `CutTrackWarnings`                      | 件数                                         | チャンネルのみ                                     |
| `DriverData.PenaltyType`                                 | 0 DT・1 SG・2 ピット・3 時間・4 減速・5 失格 | 下表                                               |
| `DriverData.PenaltyReason`                               | 種類ごとの理由の番号                         | チャンネルのみ                                     |

| ペナルティ                           | 車の旗       | `pit.planned`      | その他                           |
| ------------------------------------ | ------------ | ------------------ | -------------------------------- |
| ドライブスルー（`DriveThrough`・0）  | `black`      | `drive through`    |                                  |
| ストップアンドゴー（`StopAndGo`・1） | `black`      | `stop and go`      |                                  |
| ピットストップ（`PitStop`・2）       | `black`      | `pit stop penalty` |                                  |
| タイム（`TimeDeduction`・3）         |              |                    | 自車の `penalty_s`               |
| 減速（`SlowDown`・4）                |              |                    | チャンネルのみ（コース上で返す） |
| 失格（5）・`FinishStatus` 5          | `disqualify` |                    | `out_reason: DQ`                 |

## 自車の順位とタイム

| 項目                                                                                                       | 単位・意味      | Frame                                                 |
| ---------------------------------------------------------------------------------------------------------- | --------------- | ----------------------------------------------------- |
| `Position` / `PositionClass` / `FinishStatus`                                                              | 自車の値        | チャンネルのみ（`DriverData` の同じ値を使う）         |
| `CompletedLaps`                                                                                            | 周              | やり直しの判定                                        |
| `CurrentLapValid` / `LapValidState` / `PrevLapValid`                                                       | 周の有効        | チャンネルのみ（`DriverData.CurrentLapValid` を使う） |
| `TrackSector` / `LapDistance` / `LapDistanceFraction`                                                      | 1〜3・m・0〜1   | チャンネルのみ（`DriverData` の同じ値を使う）         |
| `LapTimeBestSelf` / `LapTimePreviousSelf`                                                                  | s               | 自車の `best_lap_s` / `last_lap_s`                    |
| `LapTimeCurrentSelf`                                                                                       | s               | `current_lap_s`                                       |
| `TimeDeltaBestSelf`                                                                                        | s、-1000 で無し | `delta_to_best_s`                                     |
| `LapTimeBestLeader` / `LapTimeBestLeaderClass`                                                             | s               | チャンネルのみ                                        |
| `SectorTimesSessionBestLap` / `SectorTimesBestSelf` / `SectorTimesPreviousSelf` / `SectorTimesCurrentSelf` | s、累積         | チャンネルのみ（`DriverData` の同じ値を使う）         |
| `LapTimeDeltaLeader` / `LapTimeDeltaLeaderClass`                                                           | s               | チャンネルのみ                                        |
| `TimeDeltaFront` / `TimeDeltaBehind`                                                                       | s               | チャンネルのみ（`DriverData` の同じ値を使う）         |
| `BestIndividualSectorTimeSelf` / `Leader` / `LeaderClass`                                                  | s               | チャンネルのみ                                        |
| `IncidentPoints`                                                                                           | 点              | `incidents`                                           |
| `DischargeRate` / `BrakeRegen`                                                                             | 0〜1            | チャンネルのみ                                        |

## 自車の状態

| 項目                                                     | 単位・意味                         | Frame                                                                  |
| -------------------------------------------------------- | ---------------------------------- | ---------------------------------------------------------------------- |
| `VehicleInfo.*`                                          | 自車の `DriverInfo`                | 自車の判定（`SlotId`・`UserId`）、`info.vehicle`                       |
| `PlayerName`                                             | 文字列                             | 自車の判定、`info.player`                                              |
| `CarSpeed`                                               | m/s                                | `speed_mps`                                                            |
| `EngineRps` / `MaxEngineRps` / `UpshiftRps`              | rad/s                              | `rpm` / `redline_rpm` / `shift_rpm`（×60/2π）                          |
| `Gear` / `NumGears`                                      | -2 無し・-1 後退・0 中立           | `gear`（-2 は `None`）/ チャンネルのみ                                 |
| `CarCgLocation` / `CarOrientation` / `LocalAcceleration` | m・rad・m/s²（単精度）             | チャンネルのみ（`Player` の倍精度を使う）                              |
| `TotalMass`                                              | kg                                 | チャンネルのみ                                                         |
| `FuelLeft` / `FuelCapacity`                              | L                                  | `fuel_l` / `fuel_capacity_l`                                           |
| `FuelPerLap`                                             | L、ゲームの推定                    | チャンネルのみ（解析は実測の周ごとの消費）                             |
| `VirtualEnergyLeft` / `Capacity` / `PerLap`              | MJ                                 | チャンネルのみ                                                         |
| `EngineWaterTemp` / `EngineOilTemp`                      | ℃                                  | `water_temp_c` / `oil_temp_c`                                          |
| `EngineOilPressure` / `FuelPressure`                     | kPa                                | `oil_press_bar` / `fuel_press_bar`（÷100）                             |
| `TurboPressure`                                          | bar                                | チャンネルのみ                                                         |
| `ThrottleRaw` / `BrakeRaw` / `ClutchRaw`                 | 0〜1、ペダルそのもの               | `throttle` / `brake`、`clutch`（1 − ペダル、1 がつながり）。無ければ下 |
| `Throttle` / `Brake` / `Clutch`                          | 0〜1、補助の後                     | 生の値が無いときだけ使う                                               |
| `SteerInputRaw` × `SteerWheelRangeDegrees` / 2           | -1〜1 × 左端から右端までの度の半分 | `steering_rad`（左を正）                                               |
| `SteerWheelRangeDegrees` / `SteerWheelMaxRotation`       | 度                                 | チャンネルのみ                                                         |
| `AidSettings.Abs` / `Tc`                                 | 0 切・1 入・5 作動中               | `abs_active` / `tc_active`                                             |
| `AidSettings.Esp` / `Countersteer` / `Cornering`         | 同上                               | チャンネルのみ                                                         |
| `Drs.Equipped` / `Available` / `Engaged`                 | 0/1                                | 装備時だけ `drs_available` / `drs_active`                              |
| `Drs.NumActivationsLeft` / `DrsNumActivationsTotal`      | 回                                 | チャンネルのみ                                                         |
| `PitLimiter`                                             | 0/1                                | 警告 `pit_limiter`                                                     |
| `PushToPass.Available` / `Engaged`                       | 1 有り・2 充電中・3 充電済         | 有りの間 `p2p_active`                                                  |
| `PtPNumActivationsTotal` / `PushToPass.AmountLeft`       | 回                                 | `p2p_count`（前者を優先、CrewChief と同じ）                            |
| `PushToPass.EngagedTimeLeft` / `WaitTimeLeft`            | s                                  | チャンネルのみ                                                         |
| `BrakeBias`                                              | 後ろへの配分（0.3 = 30 %）         | 車内設定 `brake_bias`（前への %、100 × (1 − 値)）                      |
| `TractionControlSetting`                                 | 段                                 | 車内設定 `traction_control`                                            |
| `AbsSetting`                                             | 段                                 | 車内設定 `abs`                                                         |
| `EngineMapSetting` / `EngineBrakeSetting`                | 段                                 | 車内設定 `engine_map` / `engine_brake`                                 |
| `TractionControlPercent`                                 | %                                  | チャンネルのみ                                                         |
| `BatterySoC`                                             | 0〜100 %                           | `battery_pct`（÷100）                                                  |
| `WaterLeft` / `HeadLights`                               | L・0〜2                            | チャンネルのみ                                                         |

## タイヤ・ブレーキ・損傷

四輪は `FrontLeft`・`FrontRight`・`RearLeft`・`RearRight`。

| 項目                                          | 単位・意味                                         | Frame                                                           |
| --------------------------------------------- | -------------------------------------------------- | --------------------------------------------------------------- |
| `TireType` / `TireTypeFront` / `TireTypeRear` | 0 オプション・1 プライム                           | 下の `TireSubtype*` が無いとき `tyre_compound`                  |
| `TireSubtypeFront` / `TireSubtypeRear`        | 0 primary・1 alternate・2 soft・3 medium・4 hard   | `tyre_compound`（前後が違えば `soft/medium`）                   |
| `TireRps`                                     | rad/s                                              | チャンネルのみ                                                  |
| `TireSpeed`                                   | m/s                                                | `Wheel.speed_mps`                                               |
| `TireGrip`                                    | 0〜1                                               | チャンネルのみ                                                  |
| `TireWear`                                    | 1 新品〜0                                          | `Tyre.tread`（中央）                                            |
| `TireFlatspot`                                | 0/1                                                | チャンネルのみ                                                  |
| `TirePressure`                                | kPa                                                | `Tyre.hot_kpa`・`Wheel.pressure_kpa`                            |
| `TireDirt`                                    | 0〜1                                               | チャンネルのみ                                                  |
| `TireTemp.*.CurrentTemp.Left/Center/Right`    | ℃                                                  | `Tyre.temp_c`・`Wheel.surface_c`（外・中・内。右輪は逆順）      |
| `TireTemp.*.OptimalTemp/ColdTemp/HotTemp`     | ℃                                                  | チャンネルのみ                                                  |
| `BrakeTemp.*.CurrentTemp`                     | ℃                                                  | `Wheel.brake_temp_c`                                            |
| `BrakeTemp.*.OptimalTemp/ColdTemp/HotTemp`    | ℃                                                  | チャンネルのみ                                                  |
| `BrakePressure`                               | kN                                                 | チャンネルのみ（`brake_bar` は bar のため）                     |
| `TireOnMtrl`                                  | 1 舗装・2 芝・3 土・4 砂利・5 縁石・6 コンクリート | 3 輪以上が 2〜4 で `surface: off_track`                         |
| `TireLoad`                                    | N                                                  | `Wheel.load_n`                                                  |
| `CarDamage.Engine` / `Aerodynamics`           | 1 無傷〜0 全損、-1 損傷無効                        | `Damage.engine` / `Damage.aero`（1 − 値）                       |
| `CarDamage.Suspension`                        | 同上、車全体で 1 つ                                | `Damage.suspension` の四輪に同じ値                              |
| `CarDamage.Transmission`                      | 同上                                               | チャンネルのみ。0.2 以上の損傷で警告 `damage`（他の部位も同じ） |

## 全車 `DriverData[128]`

`NumCars` 台を順位順に読む。名前も順位も無い枠と、同じ `SlotId` の 2 台目（ホットラップのゴースト）は除く。

| 項目                                                            | 単位・意味                                   | Frame                                                                  |
| --------------------------------------------------------------- | -------------------------------------------- | ---------------------------------------------------------------------- |
| `DriverInfo.Name`                                               | UTF-8                                        | `driver`                                                               |
| `DriverInfo.CarNumber`                                          | 番号                                         | `number`（-1 は `SlotId`）                                             |
| `DriverInfo.ClassId`                                            | クラスの id                                  | `class_id`、`class_name`（`class 1703` の形）                          |
| `DriverInfo.ModelId` / `TeamId` / `LiveryId` / `ManufacturerId` | id                                           | `info.drivers`（名前は出ないので `car_name`・`team` は無し）           |
| `DriverInfo.UserId` / `SlotId`                                  | id                                           | 自車の判定・`idx`                                                      |
| `DriverInfo.ClassPerformanceIndex` / `EngineType`               | 性能指数・0 エンジン・1 電気・2 ハイブリッド | `info.drivers`                                                         |
| `DriverInfo.CarWidth` / `CarLength`                             | m                                            | チャンネルのみ                                                         |
| `DriverInfo.Rating`                                             | レーティング                                 | `rating`（四捨五入、0 以下は無し）                                     |
| `DriverInfo.Reputation`                                         | 評判                                         | `license`（`reputation 72.2` の形）                                    |
| `FinishStatus`                                                  | 0 走行中・1 完走・2 DNF・3 DNQ・4 DNS・5 DQ  | `retired`（2〜5）、`out_reason`、旗 `checkered`（1）                   |
| `Place` / `PlaceClass`                                          | 1 から                                       | `position` / `class_position`                                          |
| `LapDistance` / `LapDistanceFraction`                           | m・0〜1                                      | `lap_dist_pct`（割合が無ければ距離 ÷ 全長）                            |
| `Position` / `Orientation`                                      | 世界座標 m・rad                              | チャンネルのみ                                                         |
| `TrackSector`                                                   | 1〜3                                         | チャンネルのみ（境目は `SectorStartFactors`）                          |
| `CompletedLaps`                                                 | 周                                           | `laps_completed`、`lap`（＋1）                                         |
| `CurrentLapValid`                                               | 0 無効・1 有効                               | `lap_invalidated`                                                      |
| `LapTimeCurrentSelf`                                            | s                                            | チャンネルのみ                                                         |
| `SectorTimeCurrentSelf` / `PreviousSelf`                        | s、累積（S2 は S1＋S2、S3 は周）             | `sector_s`（区間ごとに直す。この周の済んだ区間、他は前の周）           |
| `SectorTimePreviousSelf.Sector3`                                | s                                            | 他車の `last_lap_s`                                                    |
| `SectorTimeBestSelf`                                            | s、ベストの周の累積                          | `best_sector_s`（ベストの周の区間）、`.Sector3` は他車の `best_lap_s`  |
| `TimeDeltaFront`                                                | s、1 つ前の順位の車との差                    | 決勝の `gap_to_leader_s`（先頭から順に足す。途中が無ければ以降は無し） |
| `TimeDeltaBehind`                                               | s                                            | チャンネルのみ                                                         |
| `PitStopStatus`                                                 | -1 無し・0/1 未消化・2 済                    | 自車の `pit.mandatory_done`（`PitWindowStatus` より優先）              |
| `InPitlane`                                                     | 0/1                                          | `on_pit_road`。0.5 m/s 未満で `surface: in_pit_stall`                  |
| `NumPitstops`                                                   | 回                                           | チャンネルのみ                                                         |
| `Penalties.*` / `PenaltyType` / `PenaltyReason`                 | 上の「旗とペナルティ」                       | 車の旗、自車の `pit.planned`                                           |
| `CarSpeed`                                                      | m/s                                          | `extra.speed_mps`                                                      |
| `TireTypeFront/Rear` / `TireSubtypeFront/Rear`                  | 上のタイヤと同じ                             | `extra.tyre_compound`                                                  |
| `BasePenaltyWeight` / `AidPenaltyWeight`                        | kg                                           | 自車の `weight_penalty_kg`（和）                                       |
| `DrsState`                                                      | 0/1                                          | チャンネルのみ（他車の DRS の欄が無い）                                |
| `PtpState`                                                      | 0/1                                          | `extra.p2p_active`                                                     |
| `VirtualEnergy`                                                 | 0〜1                                         | チャンネルのみ                                                         |
| `EngineState`                                                   | 0 切・1 停止・2 始動中・3 作動               | 自車が走行中に 0・1 なら警告 `stalled`                                 |

## セッションの扱い

- **経過時間**: `Player.GameSimulationTime`（一時停止で止まる）
- **番号**: `SessionType`・`SessionIteration`・`EventIndex`・`TrackId`・`LayoutId` のどれかが変わったら増やす
- **やり直し**: 同じセッションで経過時間が 1 秒を超えて戻る、または自車の完了周が減ったら `uid` を変える
- **再接続**: 番号とやり直しの数はプロセスで 1 つの記録に持ち、開き直しても続ける
- **切断扱い**: 主版 0、リプレイ、`SessionType` -1、経過時間 0 以下、`VehicleInfo.SlotId` -1
- **燃料の流量**: `FuelLeft` の 3 秒の減りから `fuel_use_lph`。給油と時間の逆行で測り直す

## 出さない値

| Frame の項目                                          | 理由                         |
| ----------------------------------------------------- | ---------------------------- |
| `weather`（気温・路面温度・雨）                       | 共有メモリに天候の項目が無い |
| `car_name` / `team` / `class_name` の名前             | 共有メモリには id だけ       |
| `Tyre.core_c` / `cold_kpa` / `distance_m`             | 共有メモリに無い             |
| `Wheel.brake_bar`                                     | ゲームは kN で出す           |
| `Damage.front` / `rear` / `left` / `right` / `brakes` | 部位が分かれていない         |
| `est_lap_s` / `time_of_day_s` / `cautions`            | 共有メモリに無い             |
| 他車のギア・回転数・燃料                              | 自車だけ                     |

## 実機で確かめていないこと

ヘッダが向きや意味を書いていない項目は、次の解釈で正規化している。チャンネルには元の値が残る。

| 項目                           | 解釈                                                                                                                        |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------- |
| `Player.Local*` の軸           | `LocalAcceleration` のコメントどおり +X 左・+Y 上・+Z 後                                                                    |
| `SteerInputRaw`                | -1 が左いっぱい                                                                                                             |
| `BrakeBias`                    | ヘッダどおり後ろへの配分                                                                                                    |
| `TireTemp` の `Left` / `Right` | 車から見た左右                                                                                                              |
| `SectorTime*`・`SectorTimes*`  | 累積（CrewChief の読み方）                                                                                                  |
| `CarDamage.Suspension`         | 車全体の 1 値                                                                                                               |
| 副版ごとの追加項目             | 副版の履歴は公開されていない。`AllDriversOffset` と `DriverDataSize` で並びを確かめ、5 以外の副版も同じ並びなら全項目を読む |
