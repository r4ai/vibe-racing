//! What the studio tells the AI coach: the laps compared, where the time
//! went corner by corner and why, and the run sheet, as short text. The
//! agent reads it like an engineer's notes and can dig further with
//! `vr lab` itself, so the brief names the commands that show the same
//! numbers.

use vr_engine::render::fmt_lap;

use crate::compare::{SegmentLap, SegmentRow};
use crate::sheet::Sheet;

/// The rules of the coach, sent with the first question of a session.
pub const PRIMER: &str = "\
あなたはシムレーサーのレースエンジニアです。テレメトリ解析アプリ vr-studio から、\
ドライバーかエンジニアが相談してきます。日本語で、結論を先に、短く答えてください。\
数字は相談に書かれたものか、`vr lab` で確かめたものだけを使い、推測は推測と書いてください。\
助言は「どこで・何を・どれだけ」変えるかの形にし、多くても 3 つにしてください。";

/// What is asked when the user asks nothing in particular.
pub const DEFAULT_QUESTION: &str =
    "基準との差が大きい所から、次の周で試すことを 3 つまで、理由と一緒に教えてください。";

/// How many stretches the brief lists, the most time lost first.
pub const STRETCHES: usize = 5;

/// How many laps of the run sheet the brief lists, the last ones.
pub const SHEET_LAPS: usize = 20;

/// The open session and what is compared in it.
#[derive(Debug, Clone, Default)]
pub struct Context<'a> {
    pub session: &'a str,
    pub track: Option<&'a str>,
    pub car: Option<&'a str>,
    /// The laps compared, the reference first: their `vr lab` spec
    /// (`session:lap`), their name on screen and their time.
    pub laps: Vec<(String, String, Option<f64>)>,
    /// Each stretch, as the studio's corner table has it.
    pub rows: &'a [SegmentRow],
    pub sheet: Option<&'a Sheet>,
    /// The stretch zoomed in on, metres, when not the whole lap.
    pub window: Option<(f64, f64)>,
    /// What changed in the garage since the last run of the car on the
    /// track: `WingAngle 6 deg → 7 deg（+1 deg）`.
    pub setup_changes: Vec<String>,
    /// Each corner's best against the last run's
    /// ([`crate::sheet::corner_change`]): what the changes did.
    pub corner_change: Vec<(String, Option<f64>)>,
    /// The run compared with and this one, a line a figure
    /// ([`crate::outing::lines`]): `ベスト s: 90.100 → 89.900`.
    pub runs: Vec<String>,
    /// What the driver changed in the car on the laps compared:
    /// `L2 1234 m BB 56.5 → 56.0`.
    pub adjustments: Vec<String>,
    /// What the driver said, with the corner where it was said:
    /// `L3 1234 m（T3）アンダー 入口で逃げる` ([`crate::notes`]).
    pub notes: Vec<String>,
    /// What the driver said in the run compared with, the same way: what
    /// to check is gone, or still there.
    pub previous_notes: Vec<String>,
    /// What was set to try after the run compared with, and how it went
    /// this run ([`crate::targets::FollowUp::told`]).
    pub follow_ups: Vec<String>,
    /// What is set to try next run ([`crate::targets`]).
    pub targets: Vec<String>,
    /// The pace against the car picked in the race
    /// ([`crate::race::Rival::told`]).
    pub rival: Option<String>,
    /// The changes up of the laps compared and where the next gear pulls
    /// harder ([`crate::shift::gearing`]).
    pub gearing: Option<&'a crate::shift::Shifts>,
    /// The view open when asked (`ランシート`): what "this" means.
    pub screen: Option<&'a str>,
    /// The dashboard's panels and where they sit ([`Board::summary`]).
    ///
    /// [`Board::summary`]: crate::board::Board::summary
    pub dashboard: Option<String>,
    /// Each corner over the counted laps ([`crate::report::spreads`]):
    /// how alike the driver takes it.
    pub spreads: &'a [crate::report::CornerSpread],
}

/// `8 m 遅い` for metres further on, `5 m 早い` for metres sooner.
pub fn later(dm: f64) -> String {
    format!(
        "{:.0} m {}",
        dm.abs(),
        if dm > 0.0 { "遅い" } else { "早い" }
    )
}

/// `ブレーキ 8 m 遅い · 最低 -3.0 km/h · 全開 5 m 早い`: how the lap drove a
/// stretch against the reference; only what differs.
pub fn how(lap: &SegmentLap, reference: &SegmentLap) -> String {
    let mut out = Vec::new();
    if let (Some(a), Some(b)) = (lap.brake_m, reference.brake_m)
        && (a - b).abs() >= 2.0
    {
        out.push(format!("ブレーキ {}", later(a - b)));
    }
    if let (Some(a), Some(b)) = (lap.min_kmh, reference.min_kmh)
        && (a - b).abs() >= 0.5
    {
        out.push(format!("最低 {:+.1} km/h", a - b));
    }
    if let (Some(a), Some(b)) = (lap.throttle_m, reference.throttle_m)
        && (a - b).abs() >= 2.0
    {
        out.push(format!("全開 {}", later(a - b)));
    }
    out.join(" · ")
}

/// The brief and the question, one message to the agent.
pub fn brief(c: &Context, question: &str) -> String {
    let mut out = String::from("vr-studio からの相談です。\n");
    let about: Vec<&str> = [c.track, c.car].into_iter().flatten().collect();
    if about.is_empty() {
        out.push_str(&format!("セッション {}\n", c.session));
    } else {
        out.push_str(&format!(
            "セッション {}（{}）\n",
            c.session,
            about.join("、")
        ));
    }
    if let Some(s) = c.screen {
        out.push_str(&format!("画面は「{s}」を見ています。\n"));
    }
    if let Some(d) = &c.dashboard {
        out.push_str(&format!("ダッシュボード: {d}\n"));
    }
    if !c.laps.is_empty() {
        let laps: Vec<String> = c
            .laps
            .iter()
            .enumerate()
            .map(|(i, (_, name, t))| {
                let t = t.map_or("--".into(), fmt_lap);
                if i == 0 {
                    format!("{name} {t}（基準）")
                } else {
                    format!("{name} {t}")
                }
            })
            .collect();
        let specs: Vec<&str> = c.laps.iter().map(|(s, _, _)| s.as_str()).collect();
        out.push_str(&format!("比べている周: {}\n", laps.join("、")));
        out.push_str(&format!(
            "同じ表は `vr lab compare {}`、波形は `vr lab trace {}` で出せます。\n",
            specs.join(" "),
            specs.join(" ")
        ));
    }
    if let Some((a, b)) = c.window {
        out.push_str(&format!("いま {a:.0}〜{b:.0} m を拡大して見ています。\n"));
    }
    stretches(&mut out, c);
    if !c.setup_changes.is_empty() {
        out.push_str("\n前回（同じ車・同じコース）からのセットアップ変更:\n");
        for l in &c.setup_changes {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.corner_change.is_empty() {
        let each: Vec<String> = c
            .corner_change
            .iter()
            .map(|(n, d)| format!("{n} {}", d.map_or("--".into(), |d| format!("{d:+.3}"))))
            .collect();
        out.push_str(&format!(
            "コーナーごとの最速の差（今回 − 前回、- が速い、秒）: {}\n",
            each.join("、")
        ));
    }
    if !c.runs.is_empty() {
        out.push_str("走行の比較（前回 → 今回、有効周から）:\n");
        for l in &c.runs {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.adjustments.is_empty() {
        out.push_str("\n走行中の調整:\n");
        for l in &c.adjustments {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.notes.is_empty() {
        out.push_str("\nドライバーのコメント（データと照らして答える）:\n");
        for l in &c.notes {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.previous_notes.is_empty() {
        out.push_str("\n前回のドライバーのコメント（今回も同じか照らす）:\n");
        for l in &c.previous_notes {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.follow_ups.is_empty() {
        out.push_str("\n前回決めた課題と結果（コーナーの平均、ばらつきの範囲内なら差なし）:\n");
        for l in &c.follow_ups {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if !c.targets.is_empty() {
        out.push_str("\n次の走行の課題（決めたもの）:\n");
        for l in &c.targets {
            out.push_str(&format!("- {l}\n"));
        }
    }
    if let Some(r) = &c.rival {
        out.push_str(&format!("\nレースの相手: {r}\n"));
    }
    if let Some(g) = c.gearing {
        out.push_str(&format!(
            "\nシフトアップ（比べている周 / 基準）: {}",
            g.to_text()
        ));
    }
    if let Some(s) = c.sheet {
        sheet(&mut out, s);
    }
    spreads(&mut out, c.spreads);
    out.push_str(&format!("\n質問: {}\n", question.trim()));
    out
}

/// The stretches the second lap lost most in against the reference.
fn stretches(out: &mut String, c: &Context) {
    let mut lost: Vec<(&SegmentRow, &SegmentLap, &SegmentLap)> = c
        .rows
        .iter()
        .filter_map(|r| Some((r, r.laps.first()?, r.laps.get(1)?)))
        .collect();
    if lost.is_empty() {
        return;
    }
    let total: f64 = lost.iter().map(|(_, _, l)| l.delta_s).sum();
    lost.sort_by(|a, b| b.2.delta_s.total_cmp(&a.2.delta_s));
    let name = c.laps.get(1).map_or("2 周目", |(_, n, _)| n.as_str());
    out.push_str(&format!(
        "\n区間ごとの差（{name} − 基準、+ が遅い、損の大きい順）:\n"
    ));
    for (r, base, lap) in lost.iter().take(STRETCHES) {
        let note = how(lap, base);
        let note = if note.is_empty() {
            String::new()
        } else {
            format!("（{note}）")
        };
        out.push_str(&format!(
            "- {} {:.0}〜{:.0} m: {:+.3} s{note}\n",
            r.segment.name, r.segment.from_m, r.segment.to_m, lap.delta_s
        ));
    }
    out.push_str(&format!("合計 {total:+.3} s\n"));
}

/// The last laps of the run sheet, a line each.
/// Each corner's spread over the counted laps, a line a corner with two
/// laps or more: what is consistent, what is not.
fn spreads(out: &mut String, spreads: &[crate::report::CornerSpread]) {
    let sd = |s: Option<crate::report::Spread>, digits: usize| {
        s.map_or("--".into(), |s| format!("{:.digits$}", s.sd))
    };
    let lines: Vec<String> = spreads
        .iter()
        .filter(|c| c.time_s.is_some())
        .map(|c| {
            format!(
                "- {} {} / {} / {} / {}",
                c.corner,
                sd(c.brake_on_m, 0),
                sd(c.min_kmh, 1),
                sd(c.pickup_m, 0),
                sd(c.time_s, 3)
            )
        })
        .collect();
    if lines.is_empty() {
        return;
    }
    out.push_str(&format!(
        "コーナーごとのばらつき（有効 {} 周の σ: ブレーキ開始 m / 最低速度 km/h / アクセル踏み始め m / 区間 秒。差がこれ以下なら偶然の範囲）:\n{}\n",
        spreads[0].laps,
        lines.join("\n")
    ));
}

fn sheet(out: &mut String, s: &Sheet) {
    let lap = |t: Option<f64>| t.map_or("--".into(), fmt_lap);
    out.push_str(&format!(
        "\nランシート（クリーンな周から）: ベスト {} · 理論ベスト コーナー {} / セクター {}\n",
        lap(s.best_s),
        lap(s.ideal_by_corner_s),
        lap(s.ideal_s)
    ));
    // The pace as the run sheet tells it, so an answer quotes the same
    // numbers and says which.
    if let Some(p) = crate::pace::pace(&s.rows) {
        out.push_str(&format!(
            "ペース（ランシートと同じ数字を使う）: 燃料補正で 1 周 {} 秒（そのままなら {:+.2} 秒）· ばらつき {:.2} 秒\n",
            p.fade_s.map_or("--".into(), |f| format!("{f:+.2}")),
            p.raw_slope_s,
            p.spread_s
        ));
    }
    // Each stop: what the stint after it started from.
    for st in &s.stops {
        let mut parts = vec![format!("ピット（L{} で入る）", st.in_lap)];
        if let Some(t) = st.lost_s {
            parts.push(format!("ロス {t:.1} 秒"));
        }
        if let Some(t) = st.lane_s {
            parts.push(format!("レーン {t:.1} 秒"));
        }
        if let Some(t) = st.still_s {
            parts.push(format!("停車 {t:.1} 秒"));
        }
        if let Some(f) = st.fuel_l {
            parts.push(format!("給油 {f:.1} L"));
        }
        out.push_str(&parts.join(" · "));
        out.push('\n');
    }
    // Where the counted laps leave time on average, the most first: what
    // the run sheet's corner table shows.
    let mut losses: Vec<(&String, f64)> = s
        .corner_names
        .iter()
        .zip(crate::sheet::corner_losses(s))
        .filter_map(|(n, l)| Some((n, l?)))
        .collect();
    losses.sort_by(|a, b| b.1.total_cmp(&a.1));
    if !losses.is_empty() {
        let each: Vec<String> = losses.iter().map(|(n, l)| format!("{n} {l:.3}")).collect();
        out.push_str(&format!(
            "コーナーごとの平均との差（有効周の平均 − 最速、秒、大きい順。区間は前のコーナーの出口から）: {}\n",
            each.join("、")
        ));
    }
    let skip = s.rows.len().saturating_sub(SHEET_LAPS);
    for r in s.rows.iter().skip(skip) {
        let sectors: Vec<String> = r
            .sectors
            .iter()
            .map(|v| v.map_or("--".into(), |v| format!("{v:.3}")))
            .collect();
        let mut line = format!("- L{} {} S {}", r.lap, lap(r.time_s), sectors.join("/"));
        if let Some(f) = r.full_throttle {
            line.push_str(&format!(" 全開 {:.1}%", f * 100.0));
        }
        if let Some(t) = r.tyres_c {
            let t: Vec<String> = t.iter().map(|c| format!("{c:.0}")).collect();
            line.push_str(&format!(" タイヤ {} °C", t.join("/")));
        }
        if let Some(f) = r.fuel_l {
            line.push_str(&format!(" 燃料 {f:.2} L"));
        }
        // Where its wheels slid, the kinds that did.
        if let Some(m) = r.slides_m {
            for (m, kind) in m.iter().zip(["前輪ロック", "後輪ロック", "空転"]) {
                if *m > 0.0 {
                    line.push_str(&format!(" {kind} {m:.0} m"));
                }
            }
        }
        if let Some((n, m)) = r
            .slid_most
            .and_then(|(k, m)| Some((s.corner_names.get(k)?, m)))
        {
            line.push_str(&format!("（最多 {n} {m:.0} m）"));
        }
        for (on, mark) in [
            (r.first, "1周目"),
            (r.pit, "ピット"),
            (r.caution, "黄旗"),
            (r.incident, "インシデント"),
            (r.invalid, "無効"),
        ] {
            if on {
                line.push(' ');
                line.push_str(mark);
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::Segment;
    use crate::sheet::SheetRow;

    fn lap(n: i32, delta: f64, brake: f64, min: f64, throttle: f64) -> SegmentLap {
        SegmentLap {
            lap: n,
            time_s: 10.0 + delta,
            delta_s: delta,
            min_kmh: Some(min),
            exit_kmh: None,
            brake_m: Some(brake),
            throttle_m: Some(throttle),
        }
    }

    fn row(name: &str, from: f64, delta: f64, brake: f64) -> SegmentRow {
        SegmentRow {
            segment: Segment {
                name: name.into(),
                from_m: from,
                to_m: from + 100.0,
            },
            laps: vec![
                lap(1, 0.0, 100.0, 80.0, 200.0),
                lap(2, delta, brake, 80.0, 200.0),
            ],
        }
    }

    #[test]
    fn deltas_say_how_and_which_way() {
        let r = lap(1, 0.0, 100.0, 80.0, 200.0);
        assert_eq!(
            how(&lap(2, 0.0, 108.0, 77.0, 205.0), &r),
            "ブレーキ 8 m 遅い · 最低 -3.0 km/h · 全開 5 m 遅い"
        );
        assert_eq!(
            how(&lap(2, 0.0, 102.0, 80.5, 198.0), &r),
            "ブレーキ 2 m 遅い · 最低 +0.5 km/h · 全開 2 m 早い"
        );
        assert_eq!(how(&lap(2, 0.0, 101.9, 80.4, 201.9), &r), "");
        let mut none = r.clone();
        none.brake_m = None;
        none.min_kmh = None;
        none.throttle_m = None;
        assert_eq!(how(&lap(2, 0.0, 150.0, 50.0, 250.0), &none), "");
        assert_eq!(later(-0.4), "0 m 早い");
        assert_eq!(later(0.0), "0 m 早い");
    }

    #[test]
    fn the_brief_lists_the_biggest_losses_first_and_the_last_laps() {
        let rows: Vec<SegmentRow> = (0..7)
            .map(|i| row(&format!("T{i}"), i as f64 * 100.0, i as f64 * 0.01, 100.0))
            .chain([row("T9", 900.0, -0.05, 110.0)])
            .collect();
        let mut sheet_rows: Vec<SheetRow> = (1..=22)
            .map(|n| SheetRow {
                lap: n,
                time_s: Some(90.0 + n as f64 / 10.0),
                gap_s: None,
                sectors: vec![Some(30.0), Some(30.0), None],
                corners: Vec::new(),
                bends: Vec::new(),
                top_kmh: None,
                min_kmh: None,
                full_throttle: Some(0.6543),
                braking: None,
                coasting: None,
                fuel_l: Some(2.5),
                tyres_c: Some([80.4, 81.0, 79.6, 79.0]),
                pressures_kpa: None,
                slides_m: None,
                slid_most: None,
                pit: false,
                invalid: false,
                caution: false,
                incident: false,
                first: false,
                clean: true,
            })
            .collect();
        sheet_rows[21].pit = true;
        sheet_rows[21].caution = true;
        sheet_rows[21].invalid = true;
        sheet_rows[21].full_throttle = None;
        sheet_rows[21].tyres_c = None;
        sheet_rows[21].fuel_l = None;
        // Spun and locked the rears, not the fronts: only those told.
        sheet_rows[21].slides_m = Some([0.0, 4.0, 12.0]);
        // A corner past the names told: not said.
        sheet_rows[21].slid_most = Some((5, 9.0));
        sheet_rows[3].first = true;
        let sheet = Sheet {
            session: "s".into(),
            rows: sheet_rows,
            best_s: Some(90.1),
            sector_starts: vec![],
            game_sectors: false,
            best_sectors: vec![],
            ideal_s: Some(89.9),
            corner_names: Vec::new(),
            corner_starts: Vec::new(),
            best_corners: Vec::new(),
            bend_spans: Vec::new(),
            best_bends: Vec::new(),
            air_c: None,
            track_c: None,
            stops: Vec::new(),
            ideal_by_corner_s: None,
        };
        let c = Context {
            session: "s",
            track: Some("Spa"),
            car: Some("GT3"),
            laps: vec![
                ("s:1".into(), "L1".into(), Some(90.1)),
                ("s:2".into(), "L2".into(), None),
            ],
            rows: &rows,
            sheet: Some(&sheet),
            window: Some((818.4, 1111.6)),
            setup_changes: vec!["WingAngle 6 deg → 7 deg（+1 deg）".into()],
            corner_change: vec![("T1".into(), Some(-0.05)), ("T2".into(), None)],
            runs: vec!["ベスト s: 90.100 → 89.900".into()],
            gearing: None,
            adjustments: vec![
                "L5 1234 m BB 56.5 → 56.0".into(),
                "L5 2000 m TC 3 → 4".into(),
            ],
            notes: vec!["L3 1234 m（T3）アンダー 入口で逃げる".into()],
            previous_notes: vec!["L4 1230 m（T3）アンダー".into()],
            follow_ups: vec!["T1 を奥へ → T1 10.000 → 9.900 s（-0.100）速くなった".into()],
            targets: vec!["T2 を早めに".into()],
            rival: Some("#7 Rossi とのペース: +0.125 s/周".into()),
            screen: Some("グラフ"),
            dashboard: Some("a「T1」 · 並び a".into()),
            spreads: &[],
        };
        let b = brief(&c, "  T1 は？ ");
        let want = "vr-studio からの相談です。\n\
            セッション s（Spa、GT3）\n\
            画面は「グラフ」を見ています。\n\
            ダッシュボード: a「T1」 · 並び a\n\
            比べている周: L1 1:30.100（基準）、L2 --\n\
            同じ表は `vr lab compare s:1 s:2`、波形は `vr lab trace s:1 s:2` で出せます。\n\
            いま 818〜1112 m を拡大して見ています。\n\
            \n\
            区間ごとの差（L2 − 基準、+ が遅い、損の大きい順）:\n\
            - T6 600〜700 m: +0.060 s\n\
            - T5 500〜600 m: +0.050 s\n\
            - T4 400〜500 m: +0.040 s\n\
            - T3 300〜400 m: +0.030 s\n\
            - T2 200〜300 m: +0.020 s\n\
            合計 +0.160 s\n\
            \n\
            前回（同じ車・同じコース）からのセットアップ変更:\n\
            - WingAngle 6 deg → 7 deg（+1 deg）\n\
            コーナーごとの最速の差（今回 − 前回、- が速い、秒）: T1 -0.050、T2 --\n\
            走行の比較（前回 → 今回、有効周から）:\n\
            - ベスト s: 90.100 → 89.900\n\
            \n\
            走行中の調整:\n\
            - L5 1234 m BB 56.5 → 56.0\n\
            - L5 2000 m TC 3 → 4\n\
            \n\
            ドライバーのコメント（データと照らして答える）:\n\
            - L3 1234 m（T3）アンダー 入口で逃げる\n\
            \n\
            前回のドライバーのコメント（今回も同じか照らす）:\n\
            - L4 1230 m（T3）アンダー\n\
            \n\
            前回決めた課題と結果（コーナーの平均、ばらつきの範囲内なら差なし）:\n\
            - T1 を奥へ → T1 10.000 → 9.900 s（-0.100）速くなった\n\
            \n\
            次の走行の課題（決めたもの）:\n\
            - T2 を早めに\n\
            \n\
            レースの相手: #7 Rossi とのペース: +0.125 s/周\n\
            \n\
            ランシート（クリーンな周から）: ベスト 1:30.100 · 理論ベスト コーナー -- / セクター 1:29.900\n\
            ペース（ランシートと同じ数字を使う）: 燃料補正で 1 周 +0.16 秒（そのままなら +0.10 秒）· ばらつき 0.00 秒\n\
            - L3 1:30.300 S 30.000/30.000/-- 全開 65.4% タイヤ 80/81/80/79 °C 燃料 2.50 L\n\
            - L4 1:30.400 S 30.000/30.000/-- 全開 65.4% タイヤ 80/81/80/79 °C 燃料 2.50 L 1周目\n";
        assert!(b.starts_with(want), "{b}");
        assert!(b.contains("- L21 "), "{b}");
        assert!(!b.contains("- L2 "), "only the last 20 laps: {b}");
        assert!(
            b.ends_with("- L22 1:32.200 S 30.000/30.000/-- 後輪ロック 4 m 空転 12 m ピット 黄旗 無効\n\n質問: T1 は？\n"),
            "{b}"
        );
        // Named: where it slid most told after the kinds.
        let mut named = sheet.clone();
        named.corner_names = (1..=6).map(|k| format!("T{k}")).collect();
        let b = brief(
            &Context {
                sheet: Some(&named),
                ..c.clone()
            },
            "  T1 は？ ",
        );
        assert!(b.contains(" 空転 12 m（最多 T6 9 m） ピット"), "{b}");
        // A stop: what it took, what it knows of it.
        named.stops = vec![
            crate::race::Stop {
                in_lap: 22,
                out_lap: None,
                lane_s: Some(41.25),
                still_s: Some(25.04),
                fuel_l: Some(36.0),
                lost_s: Some(24.25),
            },
            crate::race::Stop {
                in_lap: 9,
                out_lap: Some(10),
                lane_s: None,
                still_s: None,
                fuel_l: None,
                lost_s: None,
            },
        ];
        let b = brief(
            &Context {
                sheet: Some(&named),
                ..c.clone()
            },
            "x",
        );
        assert!(
            b.contains("\nピット（L22 で入る） · ロス 24.2 秒 · レーン 41.2 秒 · 停車 25.0 秒 · 給油 36.0 L\nピット（L9 で入る）\n"),
            "{b}"
        );
        // How alike each corner is taken: the σ of each figure; a corner
        // with no time spread is left out.
        let spread = |sd: f64| crate::report::Spread {
            mean: 0.0,
            sd,
            min: 0.0,
            max: 0.0,
            best: None,
        };
        let spreads = [
            crate::report::CornerSpread {
                corner: "T1".into(),
                laps: 5,
                best_lap: Some(3),
                brake_on_m: Some(spread(2.25)),
                min_kmh: Some(spread(0.44)),
                pickup_m: None,
                time_s: Some(spread(0.0064)),
            },
            crate::report::CornerSpread {
                corner: "T2".into(),
                laps: 5,
                best_lap: None,
                brake_on_m: None,
                min_kmh: None,
                pickup_m: None,
                time_s: None,
            },
        ];
        let b = brief(
            &Context {
                spreads: &spreads,
                ..c.clone()
            },
            "x",
        );
        assert!(
            b.contains("\nコーナーごとのばらつき（有効 5 周の σ: ブレーキ開始 m / 最低速度 km/h / アクセル踏み始め m / 区間 秒。差がこれ以下なら偶然の範囲）:\n- T1 2 / 0.4 / -- / 0.006\n\n質問"),
            "{b}"
        );
        assert!(
            !brief(
                &Context {
                    spreads: &spreads[1..],
                    ..c.clone()
                },
                "x"
            )
            .contains("ばらつき（有効")
        );
        // The reason shows when the lap drove it differently.
        let rows = [row("T1", 0.0, 0.1, 110.0)];
        let one = Context {
            session: "s",
            rows: &rows,
            ..Default::default()
        };
        let b = brief(&one, DEFAULT_QUESTION);
        assert_eq!(
            b,
            format!(
                "vr-studio からの相談です。\n\
                 セッション s\n\
                 \n\
                 区間ごとの差（2 周目 − 基準、+ が遅い、損の大きい順）:\n\
                 - T1 0〜100 m: +0.100 s（ブレーキ 10 m 遅い）\n\
                 合計 +0.100 s\n\
                 \n\
                 質問: {DEFAULT_QUESTION}\n"
            )
        );
        // A lap alone: nothing to compare.
        let alone = Context {
            session: "s",
            track: Some("Spa"),
            laps: vec![("s:1".into(), "L1".into(), Some(90.1))],
            rows: &[],
            ..Default::default()
        };
        assert_eq!(
            brief(&alone, "?"),
            "vr-studio からの相談です。\n\
             セッション s（Spa）\n\
             比べている周: L1 1:30.100（基準）\n\
             同じ表は `vr lab compare s:1`、波形は `vr lab trace s:1` で出せます。\n\
             \n\
             質問: ?\n"
        );
    }

    #[test]
    fn the_brief_tells_the_changes_up() {
        let g = vr_engine::Gearing {
            shifts: vec![],
            max_rpm: 7000.0,
            limiter_rpm: None,
            limiter_s: 0.0,
            reference_limiter_s: 0.0,
            over_revs: 0,
            over_rev_at: vec![],
            reference_over_revs: 0,
        };
        let g = crate::shift::Shifts {
            gearing: g,
            laps: 4,
            usual: vec![],
            after: vec![],
            peak: None,
        };
        let c = Context {
            session: "s",
            gearing: Some(&g),
            ..Default::default()
        };
        assert_eq!(
            brief(&c, "?"),
            format!(
                "vr-studio からの相談です。\n\
                 セッション s\n\
                 \n\
                 シフトアップ（比べている周 / 基準）: {}\n\
                 質問: ?\n",
                g.to_text()
            )
        );
    }

    #[test]
    fn the_brief_names_where_the_laps_leave_time() {
        let corners = |l: i32, a: f64, b: f64| SheetRow {
            lap: l,
            time_s: Some(90.0),
            gap_s: None,
            sectors: vec![],
            corners: vec![Some(a), Some(b)],
            bends: Vec::new(),
            top_kmh: None,
            min_kmh: None,
            full_throttle: None,
            braking: None,
            coasting: None,
            fuel_l: None,
            tyres_c: None,
            pressures_kpa: None,
            slides_m: None,
            slid_most: None,
            pit: false,
            invalid: false,
            caution: false,
            incident: false,
            first: false,
            clean: true,
        };
        let mut sheet = crate::sheet::of(
            "s",
            vec![
                corners(1, 1.0, 1.0),
                corners(2, 10.0, 20.5),
                corners(3, 10.25, 20.0),
            ],
        );
        sheet.corner_names = vec!["T1".into(), "T2".into()];
        let c = Context {
            session: "s",
            sheet: Some(&sheet),
            ..Default::default()
        };
        let b = brief(&c, "?");
        assert!(
            b.contains("（有効周の平均 − 最速、秒、大きい順。区間は前のコーナーの出口から）: T2 0.250、T1 0.125\n"),
            "{b}"
        );
        sheet.corner_names.clear();
        let c = Context {
            session: "s",
            sheet: Some(&sheet),
            ..Default::default()
        };
        assert!(!brief(&c, "?").contains("平均との差"));
    }
}
