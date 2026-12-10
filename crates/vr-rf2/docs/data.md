# Le Mans Ultimate・rFactor 2 が出すデータと対応

Le Mans Ultimate（LMU）と rFactor 2（rF2）が外へ出す全てのデータと、`vr-rf2` がそれぞれをどう扱うかの一覧。
両ゲームはプラグイン向けに同じ ISI の構造（`InternalsPlugin.hpp`）を渡す。構造は一度だけ宣言し、LMU が埋める項目だけ分ける。

## 出力の経路

| 経路                       | 場所・方式                                                   | 内容                                        | 対応                                                                           |
| -------------------------- | ------------------------------------------------------------ | ------------------------------------------- | ------------------------------------------------------------------------------ |
| LMU 共有メモリ             | `LMU_Data`（ゲーム内蔵）                                     | ISI の構造一式と<br/>LMU のラッパー         | 全項目（`--game lmu`）                                                         |
| LMU 共有メモリのロック     | `LMU_SharedMemoryLockData`<br/>（書き込みが要る別の領域）    | 書き込み中の印（`busy`）                    | 見るだけ（取らない）。写す前・二度の間・後に空いていて、二度が同じ写しだけ使う |
| LMU の通知                 | `LMU_Data_DataEvent`<br/>`LMU_Data_HoldEvent`                | 更新の合図                                  | 使わない（2 ms ごとに見て足りる）                                              |
| LMU REST API               | `http://localhost:6397`                                      | ピットメニュー・ガレージ・<br/>天気予報など | ピットメニューのみ                                                             |
| rF2 共有メモリプラグイン   | `$rFactor2SMMP_*$`<br/>（rF2SharedMemoryMapPlugin が書く）   | ISI の構造をバッファごとに                  | Telemetry・Scoring・Rules・<br/>Extended・PitInfo・Weather（`--game rf2`）     |
| 同 ForceFeedback・Graphics | `$rFactor2SMMP_ForceFeedback$`<br/>`$rFactor2SMMP_Graphics$` | ハンドルの力・カメラ                        | 非対応（解析に使わない）                                                       |
| 同 MultiRules              | `$rFactor2SMMP_MultiRules$`                                  | 複数セッションの規則                        | 非対応（決勝の進行は Rules で足りる）                                          |
| 同 入力バッファ            | `$rFactor2SMMP_HWControl$` ほか                              | ゲームへの書き込み                          | 非対応（読むだけの方針）                                                       |
| 専用サーバー上のプラグイン | 名前の後ろに PID が付く                                      | 同じ構造                                    | 非対応（運営側の機能）                                                         |
| rF2 REST API               | `http://localhost:5397`                                      | ガレージ・UI                                | 非対応（ピットメニューの口が無い）                                             |
| 結果 XML                   | `UserData/Log/Results/*.xml`                                 | 終わったセッションの全車の周回              | 非対応。LMU は走行中の結果文書を `info.results_stream` へ                      |
| リプレイ                   | `UserData/Replays/*.Vcr`                                     | 独自のバイナリ                              | 非対応（仕様非公開）                                                           |
| セットアップ               | `UserData/player/Settings/<コース>/*.svm`                    | 保存したセットアップ                        | 非対応（どれを読み込んだか分からない）                                         |
| 自前の ISI プラグイン      | `Plugins/*.dll`                                              | 同じ構造の関数呼び出し                      | 非対応（共有メモリで同じ値が読める）                                           |

## 正規化の方針

- 全ての構造の全項目を、ゲームの名前のまま `Extras.channels` に出す
  - 自車のテレメトリ `telemInfo.*`、セッション `scoringInfo.*`、自車の順位表 `vehScoringInfo.*`
  - 全車の順位表は項目ごとに 1 チャンネル、値は車の配列（`vehicles.mPlace` が `[1, 2, 3]`）
  - LMU: `generic.*`。rF2: `rules.*`（参加者・指示は配列）、`extended.*`、`pitInfo.*`、`weather.*`
- 解析に使う値は `Frame` の SI 単位に直す。下の表の「Frame」列
- 予約領域（`mExpansion`）とポインタはチャンネルに出さない。rF2 では LMU が使う領域も予約領域で、`None` になる
- 0 を未取得の意味で使う項目（タイム・温度・圧力・燃料タンク）は `None` に直す
- 座標は車の座標（x 左・y 上・z 後ろ）。前と左を正に直す
- セッション情報（コース・全車・クラス・版・パス）は `Extras.info` へ

## 読み取り

- **LMU**: 全体（324 824 バイト）を二度写し、同じなら使う。違えば 4 回まで写し直す
- **rF2**: 各バッファ先頭の `mVersionUpdateBegin` / `mVersionUpdateEnd` が等しく、写した後も変わらなければ使う
- **新しいデータ**: LMU はセッション情報・テレメトリの先頭・自車の時刻のどれかが変わったとき。rF2 は Telemetry か Scoring の版が変わったとき
- 1 秒に 60 フレームまで。全車が消えたら（メニュー）`Disconnected`

## LMU のラッパー `SharedMemoryObjectOut`

ISI のヘッダーが `#pragma pack(4)` を戻した後に宣言されるので、ラッパーは既定の 8 バイト境界。

| 構造                   | 項目                                                                                  | Frame・info                                         |
| ---------------------- | ------------------------------------------------------------------------------------- | --------------------------------------------------- |
| `generic`（332）       | `events[16]` / `gameVersion` / `FFBTorque` / `appInfo`                                | チャンネル。`gameVersion` は `info.game_version`    |
| `paths`（1300）        | `userData` / `customVariables` / `stewardResults` / `playerProfile` / `pluginsFolder` | `info.paths`                                        |
| `scoring`（126 832）   | `scoringInfo` / `scoringStreamSize` / `vehScoringInfo[104]` / `scoringStream`         | 下の表。結果文書は `info.results_stream`            |
| `telemetry`（196 356） | `activeVehicles` / `playerVehicleIdx` / `playerHasVehicle` / `telemInfo[104]`         | 自車は `playerHasVehicle` のとき `playerVehicleIdx` |

## rF2 プラグインのバッファ

全て `#pragma pack(4)`。先頭に版の組、Telemetry・Scoring・Rules は `mBytesUpdatedHint` も持つ。

| バッファ              | 大きさ  | 中身                                                   | Frame・info                                                                                                 |
| --------------------- | ------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| `Telemetry`           | 241 680 | `mNumVehicles` / `mVehicles[128]`（`TelemInfoV01`）    | 自車は Scoring で `mIsPlayer` の車の `mID`                                                                  |
| `Scoring`             | 75 312  | `mScoringInfo` / `mVehicles[128]`                      | 下の表                                                                                                      |
| `Rules`               | 45 272  | `mTrackRules` / `mActions[128]` / `mParticipants[128]` | チャンネルのみ（隊列・セーフティカー）                                                                      |
| `Extended`            | 10 152  | プラグインの版・補助設定・<br/>衝突の記録・メッセージ  | `mCurrentPitSpeedLimit` → `pit.speed_limit_mps`<br/>`mPhysics` → `info.physics`、版 → `info.plugin_version` |
| `Extended` の衝突記録 | 512 枠  | `mTrackedDamages[]`                                    | 自車の枠のみ `extended.mTrackedDamages[player].*`                                                           |
| `PitInfo`             | 340     | ピットメニューで今選んでいる行                         | チャンネルのみ                                                                                              |
| `Weather`             | 632     | `mTrackNodeSize` / `mWeatherInfo`                      | チャンネルのみ                                                                                              |

## セッション `ScoringInfoV01`

| 項目                                                       | 単位・意味                                                                                                              | Frame                                                 |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| `mTrackName`                                               | コース名                                                                                                                | `track.name`                                          |
| `mSession`                                                 | 0 テスト・1〜4 練習・5〜8 予選・<br/>9 ウォームアップ・10〜13 決勝                                                      | `kind`                                                |
| `mCurrentET`                                               | s、セッションの経過                                                                                                     | `time_s`（自車の `mElapsedTime` の新しい方）          |
| `mEndET`                                                   | s、終わる時刻                                                                                                           | `time_total_s`、残りは `mEndET − mCurrentET`          |
| `mMaxLaps`                                                 | 周回制の周数（時間制は巨大な値）                                                                                        | `laps_total`（1〜9999 のとき）                        |
| `mLapDist`                                                 | m、コースの長さ                                                                                                         | `track.length_m`、`lap_dist_pct` の分母               |
| `mNumVehicles`                                             | 台数                                                                                                                    | 0 で `Disconnected`                                   |
| `mGamePhase`                                               | 0 前・1 偵察・2 グリッド・3 フォーメーション・<br/>4 カウントダウン・5 グリーン・6 FCY・<br/>7 中断・8 終了・9 一時停止 | `phase`・旗（下の「旗」）                             |
| `mYellowFlagState`                                         | -1 無効・0 無し・1 予告・2 ピット閉・<br/>3 先頭周・4 ピット開・5 最終周・6 再開・7 中断                                | 1〜5 で `caution`、5 で `one_lap_to_green`            |
| `mSectorFlag[3]`                                           | セクターごとの局所イエロー（1 で出ている）                                                                              | どれかで `yellow`。セクター別はチャンネル             |
| `mStartLight` / `mNumRedLights`                            | スタートの信号                                                                                                          | チャンネルのみ                                        |
| `mInRealtime`                                              | 運転中（モニター画面でない）                                                                                            | `on_track` の条件                                     |
| `mPlayerName` / `mPlrFileName`                             | 自分の名前・プロフィール                                                                                                | `info`                                                |
| `mDarkCloud`                                               | 0〜1                                                                                                                    | チャンネルのみ                                        |
| `mRaining`                                                 | 0〜1                                                                                                                    | `Weather.precipitation`                               |
| `mAmbientTemp` / `mTrackTemp`                              | ℃                                                                                                                       | `air_temp_c` / `track_temp_c`                         |
| `mWind`                                                    | m/s、世界座標                                                                                                           | `wind_mps`（大きさ）。北が分からないので向きは無し    |
| `mMinPathWetness` / `mMaxPathWetness`                      | 0〜1                                                                                                                    | チャンネルのみ                                        |
| `mAvgPathWetness`                                          | 0〜1                                                                                                                    | `wetness`（0.02・0.1・0.2・0.35・0.55・0.8 で区切る） |
| `mGameMode` / `mServerName` / `mMaxPlayers`                | サーバー                                                                                                                | `info`                                                |
| `mIsPasswordProtected` / `mServerPort` / `mServerPublicIP` | サーバー                                                                                                                | チャンネルのみ                                        |
| `mStartET`                                                 | s、イベント開始の時刻（0 時から）                                                                                       | rF2 の `time_of_day_s`（`mStartET + mCurrentET`）     |

LMU だけの項目（rF2 では予約領域）。

| 項目                                                        | 単位・意味           | Frame                                                   |
| ----------------------------------------------------------- | -------------------- | ------------------------------------------------------- |
| `mSessionTimeRemaining`                                     | s                    | `time_remaining_s`（正のとき）                          |
| `mTimeOfDay`                                                | s、0〜86400          | `time_of_day_s`                                         |
| `mIsFixedSetup`                                             | 0/1                  | `info.fixed_setup`                                      |
| `mTrackGripLevel`                                           | 0 グリーン〜4 飽和   | `rubber`（各段の中央、0.1〜0.9）                        |
| `mCloudCoverage`                                            | 0 快晴〜10 嵐        | `skies`（0 clear・1〜2 partly・3 mostly・4〜 overcast） |
| `mTrackLimitsStepsPerPenalty` / `mTrackLimitsStepsPerPoint` | トラックリミットの段 | `info`                                                  |

## 車ごと `VehicleScoringInfoV01`

| 項目                                                                       | 単位・意味                                | Frame                                                                                                     |
| -------------------------------------------------------------------------- | ----------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `mID`                                                                      | 枠の番号                                  | `idx`。番号の無い車の `number`                                                                            |
| `mDriverName`                                                              | 運転者                                    | `driver`                                                                                                  |
| `mVehicleName`                                                             | 車名（`#7` を含むことが多い）             | `number`（`#` の後の数字）、`car_name`（LMU は車種名を優先）                                              |
| `mTotalLaps`                                                               | 終えた周                                  | `laps_completed`、`lap` は +1                                                                             |
| `mSector`                                                                  | 0 第 3・1 第 1・2 第 2                    | セクターの境目の学習、`sector_s` の選び分け                                                               |
| `mFinishStatus`                                                            | 0 無し・1 完走・2 DNF・3 失格             | `retired`・`out_reason`、2 以上で `not_in_world`、自車の 3 で `disqualify`                                |
| `mLapDist`                                                                 | m                                         | `lap_dist_pct`（0〜1 に折り返す）                                                                         |
| `mPathLateral` / `mTrackEdge`                                              | m                                         | チャンネルのみ                                                                                            |
| `mBestSector1` / `mBestSector2`                                            | s、第 2 は第 1 との和                     | `best_sector_s` の 1・2                                                                                   |
| `mBestLapTime` / `mLastLapTime`                                            | s                                         | `best_lap_s` / `last_lap_s`                                                                               |
| `mLastSector1` / `mLastSector2`                                            | s、第 2 は和                              | `sector_s`、第 3 は周のタイムから引く                                                                     |
| `mCurSector1` / `mCurSector2`                                              | s、この周                                 | `sector_s`（通ったセクターのみ）                                                                          |
| `mNumPitstops`                                                             | 回数                                      | チャンネルのみ（`Frame` に項目が無い）                                                                    |
| `mNumPenalties`                                                            | 未消化のペナルティの数                    | 旗 `black`（秒ではないので `penalty_s` は無し）                                                           |
| `mIsPlayer`                                                                | 自車                                      | `is_player`・`player_car_idx`                                                                             |
| `mControl`                                                                 | -1 無人・0 自分・1 AI・2 他人・3 リプレイ | `info`                                                                                                    |
| `mInPits`                                                                  | ピットレーンにいる                        | `on_pit_road`                                                                                             |
| `mPlace`                                                                   | 1 から                                    | `position`、クラス内は `class_position` を数える                                                          |
| `mVehicleClass`                                                            | クラス名                                  | `class_name`、`class_id`（名前のハッシュ）                                                                |
| `mTimeBehindNext` / `mLapsBehindNext`                                      | s・周                                     | チャンネルのみ                                                                                            |
| `mTimeBehindLeader` / `mLapsBehindLeader`                                  | s・周                                     | 決勝で同一周回の車の `gap_to_leader_s`、先頭は 0                                                          |
| `mLapStartET` / `mTimeIntoLap`                                             | s                                         | チャンネルのみ                                                                                            |
| `mPos` / `mOri` / `mLocalRot` / `mLocalRotAccel` / `mLocalAccel`           | 世界・車の座標                            | チャンネルのみ                                                                                            |
| `mLocalVel`                                                                | m/s                                       | `extra.speed_mps`（大きさ）                                                                               |
| `mHeadlights` / `mServerScored` / `mIndividualPhase`                       |                                           | チャンネルのみ                                                                                            |
| `mPitState`                                                                | 0 無し・1 要求・2 進入・3 停止・4 退出    | 3 で `in_pit_stall`・`pit.service_active`、2 でレーン外なら `approaching_pits`、自車の 1 で `pit.planned` |
| `mQualification`                                                           | 予選順位                                  | 決勝の `grid_position`                                                                                    |
| `mEstimatedLapTime`                                                        | s                                         | `est_lap_s`                                                                                               |
| `mPitGroup`                                                                | チーム                                    | `team`                                                                                                    |
| `mFlag`                                                                    | 0 緑・6 青                                | 旗 `blue`                                                                                                 |
| `mUnderYellow`                                                             | FCY 中                                    | チャンネルのみ                                                                                            |
| `mCountLapFlag`                                                            | 0 数えない・1 周のみ・2 周とタイム        | rF2 の `lap_invalidated`（2 以外）                                                                        |
| `mInGarageStall`                                                           | ガレージにいる                            | `in_pit_stall`・`pit.in_stall`                                                                            |
| `mUpgradePack[16]` / `mPitLapDist` / `mBestLapSector1` / `mBestLapSector2` |                                           | チャンネルのみ                                                                                            |

LMU だけ: `mSteamID`・`mVehFilename`（`info`）、`mAttackMode`・`mFuelFraction`・`mDRSState`（チャンネルのみ）。

## 自車 `TelemInfoV01`

全車の分があるが、`Frame` に出すのは自車のみ。他車はギア・回転・タイヤ名・路面だけ使う。

| 項目                                                        | 単位・意味                     | Frame                                                              |
| ----------------------------------------------------------- | ------------------------------ | ------------------------------------------------------------------ |
| `mID` / `mDeltaTime` / `mLapNumber` / `mLapStartET`         |                                | `current_lap_s`（`mElapsedTime − mLapStartET`）                    |
| `mElapsedTime`                                              | s                              | `time_s`                                                           |
| `mVehicleName` / `mTrackName`                               |                                | チャンネルのみ                                                     |
| `mLocalVel`                                                 | m/s、x 左・y 上・z 後ろ        | `speed_mps`（大きさ）、`velocity_x_mps` = −z、`velocity_y_mps` = x |
| `mLocalAccel`                                               | m/s²                           | `lat_accel_mps2` = x、`long_accel_mps2` = −z                       |
| `mLocalRot`                                                 | rad/s、+y で右へ               | `yaw_rate_rps` = −y                                                |
| `mPos` / `mOri` / `mLocalRotAccel`                          |                                | チャンネルのみ                                                     |
| `mGear`                                                     | -1 後退・0 中立                | `gear`                                                             |
| `mEngineRPM` / `mEngineMaxRPM`                              | rpm                            | `rpm` / `redline_rpm`                                              |
| `mEngineWaterTemp` / `mEngineOilTemp`                       | ℃                              | `water_temp_c` / `oil_temp_c`                                      |
| `mUnfilteredThrottle` / `mUnfilteredBrake`                  | 0〜1、補助の前                 | `throttle` / `brake`                                               |
| `mFilteredClutch`                                           | ペダル 0〜1（1 で切れる）      | `clutch`（1 − ペダル）                                             |
| `mUnfilteredSteering`                                       | -1 左〜1 右                    | `steering_rad`（× `mPhysicalSteeringWheelRange` ÷ 2、左を正）      |
| 他の入力・`mSteeringShaftTorque`                            |                                | チャンネルのみ                                                     |
| `mFront3rdDeflection` ほか空力・車高                        | m・N                           | チャンネルのみ                                                     |
| `mFuel` / `mFuelCapacity`                                   | L                              | `fuel_l` / `fuel_capacity_l`、減り方から `fuel_use_lph`            |
| `mOverheating`                                              | 0/1                            | 警告 `water_temp`                                                  |
| `mDetached`                                                 | 車輪以外の部品が外れた         | 警告 `damage`、`Damage.aero` を 0.75 以上に                        |
| `mDentSeverity[8]`                                          | 車体 8 か所、0〜2              | `Damage.aero`（最大 ÷ 2）                                          |
| `mLastImpactET` / `mLastImpactMagnitude` / `mLastImpactPos` |                                | チャンネルのみ                                                     |
| `mSpeedLimiter`                                             | 0/1                            | 警告 `pit_limiter`                                                 |
| `mFrontTireCompoundName` / `mRearTireCompoundName`          | タイヤ名                       | `tyre_compound`（前後が違えば「前 / 後」）                         |
| `mRearBrakeBias`                                            | 後ろの割合                     | 車内設定 `brake_bias`（前の %）                                    |
| `mRearFlapActivated` / `mRearFlapLegalStatus`               | DRS、2 で許可                  | rF2 で許可の状態が 0 でない車の `drs_active` / `drs_available`     |
| `mDeltaBest`                                                | s                              | `delta_to_best_s`                                                  |
| `mElectricBoostMotorState`                                  | 0 無し・1 停止・2 駆動・3 回生 | 0 以外でハイブリッドとみなす                                       |
| `mBatteryChargeFraction`                                    | 0〜1                           | rF2 の `battery_pct`                                               |
| その他（ターボ・電動機の温度・回転など）                    |                                | チャンネルのみ                                                     |

LMU だけの項目。

| 項目                                                                                                           | 単位・意味                            | Frame                                                                                  |
| -------------------------------------------------------------------------------------------------------------- | ------------------------------------- | -------------------------------------------------------------------------------------- |
| `mLapInvalidated`                                                                                              | この周が無効                          | `lap_invalidated`                                                                      |
| `mABSActive` / `mTCActive`                                                                                     | 介入中                                | `abs_active` / `tc_active`                                                             |
| `mTC` / `mTCSlip` / `mTCCut` / `mABS`                                                                          | 段（各 `…Max` が 0 なら付いていない） | 車内設定 `traction_control` / `traction_control_slip` / `traction_control_cut` / `abs` |
| `mMotorMap` / `mMigration`                                                                                     | 段                                    | 車内設定 `ers_mode` / `brake_migration`                                                |
| `mFrontAntiSway` / `mRearAntiSway`                                                                             | 段                                    | 車内設定 `anti_roll_front` / `anti_roll_rear`                                          |
| `mStateOfCharge`                                                                                               | %                                     | `battery_pct`（÷ 100）                                                                 |
| `mVirtualEnergy`                                                                                               | 0〜1                                  | `info.virtual_energy`（`Frame` に項目が無い）                                          |
| `mRegen`                                                                                                       | kW                                    | チャンネルのみ                                                                         |
| `mTimeGapCarAhead` ほか 4 つ                                                                                   | s                                     | チャンネルのみ（差は順位表から出す）                                                   |
| `mVehicleModel`                                                                                                | 車種名                                | `car_name`                                                                             |
| `mVehicleClass`                                                                                                | 0 Hypercar〜6 GT3・8 セーフティカー   | 8 の車は `cars` から除く                                                               |
| `mSpeedLimiterActive` / `mWiperState` / `mLiftAndCoastProgress` / `mTrackLimitsSteps` / `mVehicleChampionship` |                                       | チャンネルのみ                                                                         |

## 車輪 `TelemWheelV01`

LMU では `mWheels[4]`、rF2 では `mWheel[4]`。左前・右前・左後・右後。

| 項目                                 | 単位・意味                               | Frame                                                    |
| ------------------------------------ | ---------------------------------------- | -------------------------------------------------------- |
| `mSuspensionDeflection`              | m                                        | `Wheel.travel_m`                                         |
| `mRideHeight`                        | m                                        | `Wheel.ride_height_m`                                    |
| `mBrakeTemp`                         | ℃                                        | `Wheel.brake_temp_c`                                     |
| `mRotation`                          | rad/s                                    | `Wheel.speed_mps`（`mStaticUndeflectedRadius` を掛ける） |
| `mCamber`                            | rad                                      | `Wheel.camber_rad`                                       |
| `mTireLoad`                          | N                                        | `Wheel.load_n`                                           |
| `mPressure`                          | kPa                                      | `Tyre.hot_kpa`・`Wheel.pressure_kpa`                     |
| `mTemperature[3]`                    | K、左・中・右                            | `Tyre.temp_c`・`Wheel.surface_c`（℃、外・中・内）        |
| `mTireCarcassTemperature`            | K                                        | `Tyre.core_c`                                            |
| `mWear`                              | 残り 0〜1                                | `Tyre.tread` の中央                                      |
| `mSurfaceType`                       | 0 乾・1 濡れ・2 芝・3 土・4 砂利・5 縁石 | 3 輪以上が 2〜4 で `off_track`                           |
| `mFlat`                              | パンク                                   | 警告 `flat_tyre`                                         |
| `mDetached`                          | 外れた                                   | `Damage.suspension` を 1、警告 `damage`                  |
| その他（力・滑り・内層の温度・トー） |                                          | チャンネルのみ                                           |

LMU だけ: `mOptimalTemp`（℃）・`mCompoundIndex`・`mCompoundType`（チャンネルのみ）。

## 旗

| 条件                                    | `session.flags`    |
| --------------------------------------- | ------------------ |
| `mGamePhase` 5                          | `green`            |
| `mGamePhase` 6、`mYellowFlagState` 1〜5 | `caution`          |
| `mYellowFlagState` 5                    | `one_lap_to_green` |
| `mSectorFlag` のどれかが 1              | `yellow`           |
| `mGamePhase` 7                          | `red`              |
| `mGamePhase` 8                          | `checkered`        |
| 自車の `mFlag` 6                        | `blue`             |
| 自車の `mNumPenalties` > 0              | `black`            |
| 自車の `mFinishStatus` 3                | `disqualify`       |

車ごとの `extra.flags` は、下の 3 つをその車の値で出す。

## LMU REST API のピットメニュー

`GET /rest/garage/PitMenu/receivePitMenu` の配列。各行の `name`（末尾の `:` を除く）と、`settings[currentSetting].text` を読む。
1 秒に 1 回まで聞き、答えが無ければ 15 秒待つ。250 ms で打ち切る。

| 行                                                             | 例                          | Frame・info                                                             |
| -------------------------------------------------------------- | --------------------------- | ----------------------------------------------------------------------- |
| `VIRTUAL ENERGY`                                               | `85% 17 laps`               | `pit.requested` に `virtual energy`、`info.pit_menu.virtual_energy_pct` |
| `FUEL`                                                         | `50L/5 laps`                | `pit.requested_fuel_l`、`fuel`                                          |
| `TIRES` / `FL TIRE` ほか 4 輪                                  | `New Medium ` / `No Change` | `lf tyre` ほか、`requested_compound`                                    |
| `FL PRESS` ほか 4 輪                                           | `141 (+1)`（kPa）           | `requested_kpa`                                                         |
| `REPLACE BRAKES`                                               | `Yes`                       | `brakes`                                                                |
| その他（`FUEL RATIO`・`DRIVER`・`DAMAGE`・`R WING`・`GRILLE`） |                             | `info.pit_menu.items`                                                   |

他の口（`RepairAndRefuel`・順位・天気予報・セットアップ）は使わない。形が公開されておらず版で変わる。

## セッションの扱い

- **番号**: ゲーム、`mSession`、コースが変わったら増やす
- **やり直し**: `mCurrentET` が 5 秒より多く戻る、またはグリーン後に `mGamePhase` が 5 未満へ戻ったら `uid` を変える
- **一時停止**: `mGamePhase` 9 の間は、止まる前の段階を出す
- **セクターの境目**: `mSector` が次へ進んだ位置（ピットレーン外）を車ごとに覚える。2 つの線をそれぞれ 2 回見たら中央値を `TrackInfo.sectors` に出す。0.002 周より動かない限り出した値を保つ
- **第 3 セクターのベスト**: 周のタイム − `mLastSector2` の最小を車ごとに覚える
- **燃料の流量**: 3 秒の窓で減り方を見る（1.5 秒以上たってから）。増えたら給油としてやり直す

## 実機で確かめていないこと

構造の大きさ・位置はヘッダーから計算し、テストで確かめている。値の意味は次の解釈で正規化している。チャンネルには元の値が残る。

| 項目                             | 解釈                                                                              |
| -------------------------------- | --------------------------------------------------------------------------------- |
| LMU の書き込み中                 | ロックを使わず二度写しで判定。大きな書き込みの途中を同じ値で 2 回写す可能性は残る |
| `mDentSeverity` の 8 か所        | 場所の順が不明。最大のみ使う                                                      |
| 周遅れの車の `mTimeBehindLeader` | 周遅れの車の意味が不明。同一周回の車にだけ使う                                    |
| `mWear`                          | 残り（CrewChief の読み方）                                                        |
| `mFilteredClutch`                | ペダルの踏み込み（1 で切れる）                                                    |
| `mSectorFlag`                    | 1 が局所イエロー。並びは第 1〜第 3 とみなす（チャンネルのみで使う）               |
| LMU `FUEL` の値                  | 給油後の量か足す量か不明。メニューの数字をそのまま出す                            |
| rF2 `Extended` の大きさ          | `mPluginControlInputEnabled` まで含む版（10 152 バイト）                          |
