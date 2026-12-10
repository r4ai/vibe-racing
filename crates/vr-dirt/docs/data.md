# DiRT が出すデータと対応

DiRT Rally 2.0・DiRT Rally・DiRT 4 が UDP で出すテレメトリ（Codemasters の「extradata 3」）と、`vr-dirt` がそれぞれをどう扱うかの一覧。

## 出典

| 資料                                                                                                                                               | 使った内容                                         |
| -------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- |
| [ErlerPhilipp/dr2_logger `udp_data.py`](https://github.com/ErlerPhilipp/dr2_logger/blob/master/source/dirt_rally/udp_data.py)                      | 66 個の float の並び、回転数が 10 分の 1、車輪の順 |
| [DiRT Rally の Steam 討論「UDP telemetry protocol for 'extradata > 0'?」](https://steamcommunity.com/app/310560/discussions/0/481115363869500839/) | 先頭 37 個の名前と単位、ギア 10 が後退             |
| [ErlerPhilipp/dr2_logger `docs/setup.md`](https://github.com/ErlerPhilipp/dr2_logger/blob/master/docs/setup.md)                                    | 設定ファイルの場所と `<udp>` の書き方              |

## 受け取り方

ゲームを一度起動したあと、`Documents/My Games/DiRT Rally 2.0/hardwaresettings/hardware_settings_config.xml` の `<motion_platform>` の中の `<udp>` を次のようにする（DiRT Rally・DiRT 4 も同じ）。

```xml
<udp enabled="true" extradata="3" ip="127.0.0.1" port="20777" delay="1" />
```

- 既定のポート 20777 は F1 と同じ。両方を使うならどちらかを変え、`--host 127.0.0.1:ポート` で合わせる
- `vr` は待ち受けるだけで、ゲームへは何も送らない。別の PC からは `--host 0.0.0.0`
- ゲームが送るのは走っている間だけ。メニューでは届かず、5 秒届かないとゲームが止まったとみなす

## 形式

264 バイト、リトルエンディアンの 32 ビット float が 66 個。長さがほかなら DiRT のパケットとみなさない。車輪は後ろから RL・RR・FL・FR の順。

## 値と行き先

| 値                                               | 意味                               | 行き先                                                        |
| ------------------------------------------------ | ---------------------------------- | ------------------------------------------------------------- |
| `RunTime`                                        | ステージを読み込んでからの秒       | `session.time_s`。戻ったらやり直しとして新しいセッション      |
| `LapTime`                                        | ステージの計時（スタートから）     | `current_lap_s`（0 は未スタートで無し）                       |
| `Progress`                                       | ステージ・周の進み 0..1            | `lap_dist_pct`（0..1 に収める）                               |
| `Speed`                                          | m/s                                | `speed_mps`                                                   |
| `WheelSpeed*`                                    | 車輪の速さ m/s                     | `wheels.*.speed_mps`（ロック・ホイールスピンの判定に使う）    |
| `Susp*`・`SuspVel*`                              | サスペンションの位置 mm・速さ mm/s | `wheels.*.travel_m`・`shock_mps`（m に直す）                  |
| `Throttle`・`Brake`・`Clutch`                    | 0..1                               | `throttle`・`brake`・`clutch`                                 |
| `Gear`                                           | 0 ニュートラル、1.. 前進、10 後退  | `gear`（後退は -1、ほかは無し）                               |
| `GForceLat`・`GForceLon`                         | G                                  | `lat_accel_mps2`・`long_accel_mps2`（× 9.80665）              |
| `CurrentLap`・`LapsCompleted`・`TotalLaps`       | 周・ステージの数                   | `lap`（+1）・`laps_completed`・`laps_total`・`laps_remaining` |
| `Rpm`・`MaxRpm`                                  | 回転数の 10 分の 1                 | `rpm`・`redline_rpm`（× 10）                                  |
| `CarPos`                                         | 順位（ラリーでは 0）               | `position`（0 は無し）                                        |
| `FuelInTank`・`FuelCapacity`                     | DiRT Rally 2.0 は 0                | `fuel_l`・`fuel_capacity_l`（容量 0 なら無し）                |
| `BrakeTemp*`                                     | °C                                 | `wheels.*.brake_temp_c`                                       |
| `TrackLength`                                    | ステージの長さ m                   | `track`（名前は「stage 6000 m」）。変わったら新しいセッション |
| `LastLapTime`                                    | 終わったステージ・周の時間         | `last_lap_s`。0 より大きければ `checkered`                    |
| ほか（位置・速度ベクトル・向き・スプリットなど） |                                    | `extras` の `dirt.*` チャンネルにそのまま                     |

## 読めないもの

他車・差・旗・天気・車名・ステージ名・タイヤの温度と空気圧（DiRT Rally 2.0 は 0）は送られない。ステージ名は長さで代える。
