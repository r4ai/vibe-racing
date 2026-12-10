# CrewChief との機能対応

CrewChief（レースエンジニア／スポッターの定番アプリ）が受け持つ領域ごとに、vibe-racing のどこが同じ働きをするかをまとめる。実装を読んで照合した内容で、名前はイベントの `type`・コマンド・モジュール。足りない所は末尾に分けて書く。

## 自分から伝えること（イベントと無線）

| CrewChief の領域                     | vibe-racing                                                                                                                                                                                                                                                                                                                       |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| スポッター（左右・3 ワイド・クリア） | `vr-radio` の `spotter`（ゲームの `alongside`。音声は事前に合成して待たせない）                                                                                                                                                                                                                                                   |
| 順位変動・抜かれた／抜いた           | `position_changed`、レース 1 周目の結果 `race_start`                                                                                                                                                                                                                                                                              |
| 前後とのギャップの推移               | `gap_trend`（`catching`・`caught`・`pulling_away`）                                                                                                                                                                                                                                                                               |
| ラップタイム・自己ベスト             | `lap_completed`・`personal_best`、クラスのファステスト `fastest_lap`、レース以外の周の報告（`vr say lap`: タイムと自己ベスト比、ベストラップでの順位とトップとの差、詰めるセクター）                                                                                                                                              |
| フラッグ（黄・青・赤・チェッカー）   | `flag_raised`・`flag_cleared`、前方の停止車 `stopped_ahead`、前方のコースアウト・スロー走行の車 `incident_ahead`（分かるコースはコーナー名付き）、ペースカーの扱い `pace`、隊列で付く車と列 `pace_order`、チェッカーで最終順位                                                                                                    |
| マルチクラス・周回遅れ               | `traffic`（`faster_class`・`slower_class`（前の遅いクラスと、それが争っているか `battling`）・`being_lapped`・`lapping`）                                                                                                                                                                                                         |
| ピット（窓・ボックス・速度）         | `pit_window`、義務ピットの未消化 `mandatory_stop`（閉まる直前・逃した。作戦の案も窓の中で止まる）、作戦の `box_this_lap` 等（`strategy`）、ピットボックスまでの距離、`pit_speeding`（リミッターの入れ忘れを先に言う）、入口の手前でリミッターが切れていれば `pit_limiter_off`、作業が終われば `pit_stop_done`（ゴー、ゴー、ゴー） |
| ライバルの追跡                       | `vr rival` で指名した車を毎周 `rival`（差・推移・前周の比較）。`vr live` の `rival_*` を無線の `when` に使える                                                                                                                                                                                                                    |
| ライバルのピット                     | `pit_entry`・`pit_exit`（他車はレース中に「◯号車がピットイン」。クラスのトップは離れていても `is_leader`）、タイヤの種類の変更 `tyre_change`、クラスのトップの交代 `leader_changed`、`driver_changed`、`retired`                                                                                                                  |
| 燃料・バッテリー                     | `fuel_low`、折り返しの `fuel_check`（足りる・ぎりぎり・節約の目標・給油が要る）、`vr fuel`（1 周の消費・完走までの量・給油を 1 回減らせる 1 周の目標 `save_target_l`）、作戦の `fuel_stop`、ハイブリッドのバッテリー `battery`（25・10 %、前の周の使用量と、その使い方であと何周もつか）                                          |
| タイヤ                               | `tyre_temp`（熱すぎ・冷えすぎ）、`tyre_wear`（50・30・15 %）、空気の抜け `tyre_pressure_loss`、ロック `lock_up`・ホイールスピン `wheel_spin`（コーナー名付き）                                                                                                                                                                    |
| ブレーキ                             | `brake_temp`                                                                                                                                                                                                                                                                                                                      |
| エンジン                             | エンストの `engine_stalled`、`damage`（ゲームの警告灯。灯のないゲームは水温・油温を車のいつもの値と比べる）                                                                                                                                                                                                                       |
| 損傷・インシデント・ペナルティ       | `damage`、部位ごとの損傷の段階 `part_damage`（軽い・大きい・壊れた）、`incident`（上限があれば残り）、`penalty`、消化するペナルティ `penalty_to_serve`（ドライブスルー・ストップ＆ゴーなど。出た・最後の周・消化・取り消し）、`lap_invalidated`、`off_track`                                                                      |
| 天候・路面                           | `weather_changed`、`track_temp`                                                                                                                                                                                                                                                                                                   |
| 追い越し補助                         | `push_to_pass`（使い終えるたびに残り。単位はゲームの値）、`drs_available`（レースで使えるようになったとき、1 周に 1 回まで）                                                                                                                                                                                                      |
| 残り時間・残り周回                   | `race_progress`（折り返し、残り 10・5・2 分、5・2 周）、レース以外の `session_clock`                                                                                                                                                                                                                                              |
| 作戦（アンダーカット等）             | `strategy`（`undercut_threat`・`undercut_chance`・`overcut_chance`・`cheap_stop`・`plan`）、`vr strategy`・`vr forecast`                                                                                                                                                                                                          |

## 聞かれて答えること

CrewChief の音声コマンド（「前とのギャップは」「燃料は」など）は、ドライバーの声を `vr-radio` が文字にし、AI が `vr` のコマンドで答える。決まった質問は `vr say <話題>` が日本語の一言で返す。CrewChief にない答え方もある。

- `vr query` で、記録したセッションの全フレーム・全車・各周の各コーナーを SQL で引ける
- `vr driver`（相手 1 台の詳細）、`vr sectors`・`vr handling`（どこで失っているか、挙動と直し方）
- `vr mcp` で全コマンドを MCP のツールとして使える。`--select` で答えの一部だけを取れる

## ゲームへの指示

CrewChief のピットメニュー操作やマクロに当たるのが `vr control`。

- ピット指示（給油量・完走分 `--to-finish`・タイヤ・空気圧・修理・ティアオフ）、チャット、マクロ、記録、セットアップファイル
- 車内設定（ブレーキバランス・TC・ABS）をキーで押し、テレメトリーで目標値まで動いたのを確かめて止める
- 権限は `control.json`。既定でピットと車内設定は確認なしで実行、バイパスで全部自動にできる。上限・回数制限・ログ付き

## 対応ゲーム

| ゲーム                                 | vibe-racing                                              |
| -------------------------------------- | -------------------------------------------------------- |
| iRacing                                | `vr-iracing`（共有メモリ・セッション YAML・ピット指示）  |
| Automobilista 2                        | `vr-ams2`（`$pcars2$`）                                  |
| Assetto Corsa                          | `vr-ac`（共有メモリ・CrewChief のアプリのページ・UDP）   |
| Assetto Corsa Competizione             | `vr-acc`（共有メモリ・放送プロトコル）                   |
| RaceRoom                               | `vr-r3e`（`$R3E`）                                       |
| Le Mans Ultimate・rFactor 2            | `vr-rf2`（`LMU_Data` と REST、rF2SharedMemoryMapPlugin） |
| F1 25                                  | `vr-f1`（UDP）                                           |
| Forza Motorsport・Forza Horizon        | `vr-forza`（Data Out。自車のみ）                         |
| Live for Speed                         | `vr-lfs`（OutGauge・OutSim・InSim）                      |
| BeamNG.drive（CrewChief は未対応）     | `vr-lfs`（OutGauge・OutSim。自車のみ）                   |
| DiRT Rally 2.0・DiRT Rally・DiRT 4     | `vr-dirt`（UDP extradata 3。自車のみ）                   |
| CrewChief だけのもの（GTR2・GSC など） | 未対応                                                   |

## 足りないもの

領域としては揃ったが、CrewChief より狭いところが残る。

- タイヤの空気圧は抜け（`tyre_pressure_loss`）だけで、車ごとの適正値に対する高すぎ・低すぎは言わない。温度も車に関係なく決まった値（110 °C・55 °C）で比べる
- ロック（`lock_up`）とホイールスピン（`wheel_spin`）は、ゲームが走行中に車輪の速度を出すときだけ（iRacing は走行中に出さず、テレメトリーファイルの解析 `vr handling` で見る）
- 部位ごとの損傷（`part_damage`）は、ゲームが部位の損傷を出すとき（AC・AMS2・F1）だけ。iRacing は修理の要否の警告だけ
- コーナー名（`incident_ahead`・`lock_up`・`wheel_spin`）は、名前を持っているコース（鈴鹿・スパ）だけ。ほかでは付かない
- ピット作業の終わり（`pit_stop_done`）は、ゲームが作業中かボックスに止まっているかを出すとき（iRacing・AMS2・RaceRoom・LMU・rFactor 2・F1 25・LFS）だけ。AC・ACC・Forza・BeamNG では言わない
