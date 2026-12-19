# ボタン割り当ての統一

ハンコン・ボタンボックス・ペダルの割り当てを 1 つのプロファイルにまとめ、各ゲームの操作設定へ書き込む仕組み。
新しいデバイスを買うたびにゲームごとに割り当て直す手間をなくす。

## 構成

```mermaid
flowchart LR
    Game1["設定済みのゲーム<br/>（AC・ACC）"]
    Profile[("プロファイル<br/>bindings/&lt;名前&gt;.json")]
    Core["vr-core::bind<br/>Profile・Action・Input"]
    AC["vr-ac::bindings<br/>controls.ini"]
    ACC["vr-acc::bindings<br/>controls.json"]
    Guide["手順<br/>EVO・iRacing・F1 25"]
    CLI["vr bind<br/>（CLI・MCP）"]
    Studio["解析アプリ<br/>ボタン割り当て画面"]
    Bind["vr-bind<br/>保存・取り込み・書き込み"]

    Game1 -->|import| Bind
    CLI --> Bind
    Studio --> Bind
    Bind <--> Profile
    Bind --> AC
    Bind --> ACC
    Bind --> Guide
    AC --> Core
    ACC --> Core
    Guide --> Core
```

| 層       | 置き場所                                                         | 役割                                                                   |
| -------- | ---------------------------------------------------------------- | ---------------------------------------------------------------------- |
| モデル   | `vr-core::bind`                                                  | 操作（`Action`・`Axis`）、入力、デバイス、問題の検出、文字コード       |
| アダプタ | `vr-ac::bindings`・`vr-acc::bindings`                            | ゲームのファイルの読み書き。ゲーム固有の名前はここだけ                 |
| 手順     | `vr-ac::bindings::evo_menu`・`vr-iracing`・`vr-f1` の `bindings` | 書けないゲームのメニュー名                                             |
| 共有     | `vr-bind`                                                        | プロファイルの保存、取り込み、バックアップ、書き込み、ゲームごとの有無 |
| 入口     | `vr-cli::bind`（`vr bind`、`vr mcp` の `bind_*`）                | 引数と出力                                                             |
| 画面     | `vr-studio` の `app/controls.rs`                                 | 表で編集、書き込む前に変わる件数、手で設定するゲームの手順             |

## プロファイル

`%LOCALAPPDATA%\vibe-racing\bindings\<名前>.json`（`VR_BINDINGS` で上書き）。

```json
{
  "name": "gt3",
  "devices": [{ "id": "wheel", "name": "Simucube 2 Pro", "usb": "16D0:0D60" }],
  "buttons": { "gear_up": "wheel:6", "tc_up": "wheel:hat1:up", "pit_limiter": "key:Alt+L" },
  "axes": { "steer": "wheel:x", "brake": "pedals:rz" }
}
```

- **デバイスは製品で識別**: USB の VID:PID（DirectInput の製品 GUID の先頭 32 bit）、無ければ製品名。USB ポートや PC が変わっても同じプロファイルが使える
- **instance**: ACC が覚えている DirectInput のインスタンス GUID。同じ製品を 2 台繋ぐときの区別
- **ボタン番号は 1 から**: Windows の「USB ゲーム コントローラー」画面と同じ。ファイルの DirectInput 番号（0 から）への変換はアダプタ
- **入力は文字列**: `wheel:6`・`wheel:hat1:up`・`key:Ctrl+T`・`pedals:z`。CLI でもエージェントでも 1 語で書ける
- **キー名**: `vr control` の `keys` と同じ（`vr-core::keys`）
- **デバイス ID は種類で**: 取り込むと製品名から `wheel`・`pedals`・`shifter`・`handbrake`・`box` を付ける（2 台目は `wheel-2`）。入力を短く書けるように。どれにも当たらない製品は名前の slug

## 画面

解析アプリのセッション一覧の「ボタン割り当て」から開く。操作をグループ（ハンドル・ペダル、シフト、電子制御…）ごとに 1 行で並べ、行を押すと入力を書き換える。右端の印はその操作があるゲーム。
右の欄は書き込んだら何件変わるかをゲームごとに常に出す（書き込む前の確認を別の画面にしない）。手で設定するゲームは「手順」でメニュー名と押すボタンを開く。
プロファイルに無いデバイスの入力は確定しない（打ち間違いでどのゲームにも効かない割り当てを残さない）。押して覚える入力（DirectInput の読み取り）はまだ無い

## ゲームごとの対応

| ゲーム  | ファイル                                                    | 形式                        | 対応     |
| ------- | ----------------------------------------------------------- | --------------------------- | -------- |
| AC      | `Documents\Assetto Corsa\cfg\controls.ini`                  | INI                         | 読み書き |
| ACC     | `Documents\Assetto Corsa Competizione\Config\controls.json` | JSON（UTF-16 のこともある） | 読み書き |
| AC EVO  | `Documents\ACE`（中身の形式は未公開）                       | 不明                        | 手順     |
| iRacing | `Documents\iRacing\controls.cfg`                            | 非公開のバイナリ            | 手順     |
| F1 25   | Steam のセーブ（`userdata\…\remote`）                       | 暗号化                      | 手順     |

### 判断の根拠

- **書けるものだけ書く**: iRacing の `controls.cfg` は形式が非公開で、外部の解析も鍵盤の割り当てだけを書き換える段階。推測で書くと全割り当てを失うので、メニュー名と押すボタンの手順にとどめる
- **F1 25 は書かない**: 利用者の割り当てはセーブ内で暗号化。インストール先の `actionmaps` XML はプリセットで、ゲーム内の割り当ては上書きされる
- **AC EVO は手順**: 保存先のフォルダ以外が公開されていない。形式が分かれば `vr-ac` に足す
- **元のファイルを残す**: 書き込み前に `<名前>.vr-<UNIX 秒>.bak` を同じフォルダへコピーし、一時ファイルからの名前変更で置き換える
- **触らない行は残す**: AC は行単位で編集し、改行コード・コメント・未知のセクションを保つ。ACC は JSON の値を保ち、浮動小数は丸めない（キーの順はアルファベット順に並び直る）
- **二重割り当てを残さない**: プロファイルが使うボタンは、そのゲームの他の操作から外す。外したものは変更として報告する
- **書けない理由を返す**: ゲームに無い操作、AC が持てないハット・修飾キー、ACC が知らないデバイスは `skipped` に理由付きで返す

### ゲーム側の名前

| 操作            | AC（セクション） | ACC（`instantActionCode`） |
| --------------- | ---------------- | -------------------------- |
| `gear_up`       | `GEARUP`         | `GearUp`                   |
| `tc_up`         | `TCUP`           | `IncreaseTC`               |
| `abs_up`        | `ABSUP`          | `IncreaseABS`              |
| `bias_front`    | `BALANCEUP`      | `IncreaseBrakeBias`        |
| `engine_map_up` | なし             | `IncreaseEngineMap`        |
| `pit_limiter`   | なし             | `PitLimiter`               |
| `ignition`      | なし             | `IgnitionSequenceOn`       |

全表はアダプタの `section`（AC）・`code`（ACC）。軸は AC の `STEER`・`THROTTLE`・`BRAKES`・`CLUTCH`・`HANDBRAKE`（`JOY`・`AXLE`）と ACC の `raceCommandAxisList`（`axisCode` が `Steer`・`Gas`・`Brake`・`Clutch`・`Handbrake`）。

### 未検証の点

- ACC のハット（`powIndex`・`powValue`）とキーボード（`keyboardSettings.raceCommandButtonList`）は、公開されているファイル例のパッド側の書式に合わせた
- AC の `[CONTROLLERS]` に新しいデバイスを足したとき、ゲームが `PGUIDn` で対応付けること
