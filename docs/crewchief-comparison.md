# CrewChief との機能対応

CrewChief（レースエンジニア／スポッターの定番アプリ）が受け持つ領域ごとに、vibe-racing のどこが同じ働きをするかをまとめる。実装を読んで照合した内容で、名前はイベントの `type`・コマンド・モジュール。足りない所は末尾に分けて書く。

## 自分から伝えること（イベントと無線）

| CrewChief の領域                     | vibe-racing                                                                                                                           |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| スポッター（左右・3 ワイド・クリア） | `vr-radio` の `spotter`（ゲームの `alongside`。音声は事前に合成して待たせない）                                                       |
| 順位変動・抜かれた／抜いた           | `position_changed`、レース 1 周目の結果 `race_start`                                                                                  |
| 前後とのギャップの推移               | `gap_trend`（`catching`・`caught`・`pulling_away`）                                                                                   |
| ラップタイム・自己ベスト             | `lap_completed`・`personal_best`、クラスのファステスト `fastest_lap`                                                                  |
| フラッグ（黄・青・赤・チェッカー）   | `flag_raised`・`flag_cleared`、前方の停止車 `stopped_ahead`、ペースカーの扱い `pace`、チェッカーで最終順位                            |
| マルチクラス・周回遅れ               | `traffic`（`faster_class`・`being_lapped`・`lapping`）                                                                                |
| ピット（窓・ボックス・速度）         | `pit_window`、作戦の `box_this_lap` 等（`strategy`）、ピットボックスまでの距離、`pit_speeding`（リミッターの入れ忘れを先に言う）      |
| ライバルの追跡                       | `vr rival` で指名した車を毎周 `rival`（差・推移・前周の比較）。`vr live` の `rival_*` を無線の `when` に使える                        |
| ライバルのピット                     | `pit_entry`・`pit_exit`（他車はレース中に「◯号車がピットイン」）、`driver_changed`、`retired`                                         |
| 燃料・バッテリー                     | `fuel_low`、`vr fuel`（1 周の消費・完走までの量）、作戦の `fuel_stop`、ハイブリッドのバッテリー `battery`（25・10 %、前の周の使用量） |
| タイヤ                               | `tyre_temp`（熱すぎ・冷えすぎ）、`tyre_wear`（50・30・15 %）                                                                          |
| ブレーキ                             | `brake_temp`                                                                                                                          |
| エンジン                             | `damage`（ゲームの警告灯。灯のないゲームは水温・油温を車のいつもの値と比べる）                                                        |
| 損傷・インシデント・ペナルティ       | `damage`、`incident`（上限があれば残り）、`penalty`、`lap_invalidated`、`off_track`                                                   |
| 天候・路面                           | `weather_changed`、`track_temp`                                                                                                       |
| 追い越し補助                         | `push_to_pass`（使い終えるたびに残り。単位はゲームの値）、`drs_available`（レースで使えるようになったとき、1 周に 1 回まで）          |
| 残り時間・残り周回                   | `race_progress`（折り返し、残り 10・5・2 分、5・2 周）、レース以外の `session_clock`                                                  |
| 作戦（アンダーカット等）             | `strategy`（`undercut_threat`・`undercut_chance`・`overcut_chance`・`cheap_stop`・`plan`）、`vr strategy`・`vr forecast`              |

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

## 足りないもの

照合した範囲では、CrewChief の領域で対応するものが無いものは残っていない。
