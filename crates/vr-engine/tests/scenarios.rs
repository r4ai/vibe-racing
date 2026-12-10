//! Hand-built frames for the paths the synthetic race does not reach:
//! practice / qualifying, multi-class, timed races, fallbacks and resets.

use vr_core::*;
use vr_engine::*;

fn car(idx: usize, pos: u32, laps: i32, pct: f64) -> CarState {
    CarState {
        idx,
        number: format!("{}", idx + 10),
        driver: format!("Driver {idx}"),
        team: None,
        car_name: None,
        class_name: Some("GT3".into()),
        class_id: Some(1),
        rating: None,
        is_player: false,
        position: Some(pos),
        class_position: Some(pos),
        lap: Some(laps + 1),
        laps_completed: Some(laps),
        lap_dist_pct: Some(pct),
        on_pit_road: false,
        surface: TrackSurface::OnTrack,
        last_lap_s: Some(100.0),
        best_lap_s: Some(99.0),
        gap_to_leader_s: None,
        est_lap_s: Some(100.0),
        extra: Default::default(),
    }
}

fn frame(kind: SessionKind, t: f64, cars: Vec<CarState>, player: usize) -> Frame {
    Frame {
        game: "test".into(),
        tick: t as u64,
        timestamp_ms: (t * 1000.0) as i64,
        session: SessionState {
            session_num: 0,
            kind,
            phase: SessionPhase::Racing,
            time_s: t,
            time_remaining_s: None,
            laps_remaining: None,
            laps_total: None,
            flags: vec![Flag::Green],
            track: Some(TrackInfo {
                name: "Test Ring".into(),
                config: None,
                length_m: None,
                sectors: Vec::new(),
            }),
            uid: None,
            time_total_s: None,
            time_of_day_s: None,
            pace_mode: None,
            incident_limit: None,
            cautions: None,
            caution_laps: None,
        },
        player_car_idx: Some(player),
        player: Some(PlayerTelemetry {
            on_track: true,
            fuel_l: Some(20.0),
            ..Default::default()
        }),
        cars,
        weather: None,
    }
}

fn state() -> RaceState {
    RaceState::new("test", SourceKind::Live, Capabilities::ALL)
}

#[test]
fn practice_gap_is_best_lap_delta() {
    let mut a = car(0, 1, 3, 0.2);
    a.best_lap_s = Some(98.5);
    let mut me = car(1, 2, 3, 0.9);
    me.best_lap_s = Some(99.25);
    let mut c = car(2, 3, 3, 0.5);
    c.best_lap_s = Some(100.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Practice, 10.0, vec![a, me, c], 1));
    let b = st.brief().unwrap();
    let ahead = b.ahead.as_ref().unwrap();
    assert_eq!(ahead.mode, GapMode::BestLap);
    assert!((ahead.gap_s.unwrap() - 0.75).abs() < 1e-9);
    assert!((b.behind.as_ref().unwrap().gap_s.unwrap() - 0.75).abs() < 1e-9);
    assert!(b.to_text().contains("best-lap delta"));
    // Position changes outside races are not events.
    assert!(
        !st.event_log()
            .last(50)
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionChanged { .. }))
    );
}

#[test]
fn race_gap_falls_back_to_track_progress() {
    let a = car(0, 1, 5, 0.50);
    let me = car(1, 2, 5, 0.40);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 10.0, vec![a, me], 1));
    let g = st.brief().unwrap().ahead.unwrap();
    assert_eq!(g.mode, GapMode::TrackProgress);
    // 0.1 lap × 100 s reference lap (last lap).
    assert!((g.gap_s.unwrap() - 10.0).abs() < 1e-6, "{g:?}");
    assert_eq!(g.laps, 0);
    assert!(st.brief().unwrap().to_text().contains("(est)"));
}

#[test]
fn lapped_gap_reports_whole_laps() {
    let mut a = car(0, 1, 7, 0.6);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 5, 0.5);
    me.gap_to_leader_s = Some(210.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 10.0, vec![a, me], 1));
    let b = st.brief().unwrap();
    let g = b.ahead.as_ref().unwrap();
    assert_eq!(g.laps, 2);
    assert_eq!(g.mode, GapMode::RaceTime);
    assert!(b.to_text().contains("+2L"), "{}", b.to_text());
}

#[test]
fn leader_has_no_car_ahead() {
    let mut me = car(0, 1, 5, 0.5);
    me.gap_to_leader_s = Some(0.0);
    let mut b = car(1, 2, 5, 0.45);
    b.gap_to_leader_s = Some(5.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 10.0, vec![me, b], 0));
    let br = st.brief().unwrap();
    assert!(br.ahead.is_none());
    assert!((br.behind.as_ref().unwrap().gap_s.unwrap() - 5.0).abs() < 1e-9);
    assert!(br.to_text().contains("ahead: none (leading)"));
    let g = st.gaps(&GapParams::default()).unwrap();
    assert!(g.to_text().contains("ahead: none"));
}

#[test]
fn multi_class_scopes_to_player_class() {
    let mut proto = car(0, 1, 5, 0.9);
    proto.class_id = Some(2);
    proto.class_name = Some("LMP2".into());
    proto.class_position = Some(1);
    let mut gt_lead = car(1, 2, 5, 0.6);
    gt_lead.class_position = Some(1);
    let mut me = car(2, 3, 5, 0.55);
    me.class_position = Some(2);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 10.0, vec![proto, gt_lead, me], 2));

    let b = st.brief().unwrap();
    assert_eq!(
        b.ahead.as_ref().unwrap().car.idx,
        1,
        "ahead is the GT3 leader, not the prototype"
    );
    let text = b.to_text();
    assert!(text.contains("you: class GT3 P2/2 (overall P3/3"), "{text}");

    let s = st.standings(&StandingsParams::default()).unwrap();
    assert!(s.class_only);
    assert_eq!(s.rows.len(), 2);
    assert!(s.to_text().starts_with("[test live"), "{}", s.to_text());
    assert!(s.to_text().contains("class standings:"));
    let all = st
        .standings(&StandingsParams {
            class_only: Some(false),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(all.rows.len(), 3);
    assert!(all.to_text().contains("\nstandings:"));
}

#[test]
fn nearby_marks_other_class_and_lapped_cars() {
    let mut me = car(0, 1, 10, 0.50);
    me.class_position = Some(1);
    // Other class car 1 s ahead on track, a lap up.
    let mut fast = car(1, 2, 11, 0.51);
    fast.class_id = Some(2);
    fast.class_name = Some("LMP2".into());
    // Same class car 2 s behind on track, a lap down.
    let slow = car(2, 3, 9, 0.48);
    // Far away car is excluded.
    let far = car(3, 4, 10, 0.9);
    // Car in the pits is excluded.
    let mut pit = car(4, 5, 10, 0.505);
    pit.on_pit_road = true;
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        10.0,
        vec![me, fast, slow, far, pit],
        0,
    ));
    let g = st.gaps(&GapParams::default()).unwrap();
    assert_eq!(g.nearby.len(), 2, "{:?}", g.nearby);
    let fast = g.nearby.iter().find(|r| r.car.idx == 1).unwrap();
    assert!(!fast.same_class);
    assert_eq!(fast.lap_diff, 1);
    assert!((fast.rel_s - 1.0).abs() < 1e-6);
    let slow = g.nearby.iter().find(|r| r.car.idx == 2).unwrap();
    assert_eq!(slow.lap_diff, -1);
    assert!((slow.rel_s + 2.0).abs() < 1e-6);
    let text = g.to_text();
    assert!(text.contains("[other class LMP2]"), "{text}");
    assert!(text.contains("[lapping you +1L]"), "{text}");
    assert!(text.contains("[lapped car -1L]"), "{text}");
    // Narrow window.
    let g = st
        .gaps(&GapParams {
            car: None,
            window_s: Some(1.5),
        })
        .unwrap();
    assert_eq!(g.nearby.len(), 1);
}

#[test]
fn nearby_empty_text() {
    let me = car(0, 1, 10, 0.5);
    let far = car(1, 2, 10, 0.9);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![me, far], 0));
    assert!(
        st.gaps(&GapParams::default())
            .unwrap()
            .to_text()
            .contains("nobody close")
    );
}

#[test]
fn fuel_instant_estimate_and_timed_race() {
    let me = car(0, 1, 2, 0.25);
    let mut f = frame(SessionKind::Race, 10.0, vec![me], 0);
    f.session.time_remaining_s = Some(450.0);
    let p = f.player.as_mut().unwrap();
    p.fuel_l = Some(50.0);
    p.fuel_use_lph = Some(72.0); // 2 L per 100 s lap
    p.fuel_capacity_l = Some(100.0);
    let mut st = state();
    st.ingest(f);
    let fuel = st.fuel().unwrap().fuel.unwrap();
    assert_eq!(fuel.basis, FuelBasis::Instant);
    assert!((fuel.per_lap_l.unwrap() - 2.0).abs() < 1e-9);
    assert!((fuel.laps_of_fuel.unwrap() - 25.0).abs() < 1e-9);
    // 0.25 + 4.5 laps of time -> finish line after 5 laps: 4.75 laps to drive.
    assert!(
        (fuel.laps_to_finish.unwrap() - 4.75).abs() < 1e-9,
        "{fuel:?}"
    );
    assert!((fuel.to_finish_l.unwrap() - (9.5 - 50.0)).abs() < 1e-9);
    assert_eq!(fuel.add_with_margin_l, Some(0.0));
    assert_eq!(fuel.last_lap_on_fuel, Some(2 + 25));
    let text = st.fuel().unwrap().to_text();
    assert!(text.contains("instant estimate"), "{text}");
    assert!(text.contains("enough, surplus 40.5L"), "{text}");
    assert!(text.contains("/100L"), "{text}");
}

#[test]
fn fuel_unknown_without_consumption() {
    let me = car(0, 1, 2, 0.25);
    let mut f = frame(SessionKind::Race, 10.0, vec![me], 0);
    f.player.as_mut().unwrap().fuel_use_lph = None;
    let mut st = state();
    st.ingest(f);
    let fuel = st.fuel().unwrap().fuel.unwrap();
    assert_eq!(fuel.basis, FuelBasis::None);
    assert!(fuel.laps_of_fuel.is_none());
    assert!(
        st.fuel()
            .unwrap()
            .to_text()
            .contains("per-lap usage unknown")
    );
}

#[test]
fn laps_to_finish_respects_phase_and_lap_count() {
    let me = car(0, 1, 2, 0.25);
    let mut f = frame(SessionKind::Race, 10.0, vec![me.clone()], 0);
    f.session.laps_remaining = Some(3);
    f.player.as_mut().unwrap().fuel_use_lph = Some(36.0);
    let mut st = state();
    st.ingest(f.clone());
    assert!((st.fuel().unwrap().fuel.unwrap().laps_to_finish.unwrap() - 2.75).abs() < 1e-9);

    f.session.phase = SessionPhase::Checkered;
    st.ingest(f.clone());
    assert_eq!(st.fuel().unwrap().fuel.unwrap().laps_to_finish, Some(0.0));
    f.session.phase = SessionPhase::CoolDown;
    st.ingest(f);
    assert_eq!(st.fuel().unwrap().fuel.unwrap().laps_to_finish, Some(0.0));
}

#[test]
fn pending_lap_waits_for_new_time_then_times_out() {
    let mut me = car(0, 1, 1, 0.99);
    me.last_lap_s = Some(100.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 100.0, vec![me.clone()], 0));
    // Crossing the line, the game has not published the new lap time yet.
    me.laps_completed = Some(2);
    me.lap_dist_pct = Some(0.01);
    st.ingest(frame(SessionKind::Race, 101.0, vec![me.clone()], 0));
    assert!(st.laps(&LapsParams::default()).unwrap().laps.is_empty());
    // New time arrives.
    me.last_lap_s = Some(99.5);
    st.ingest(frame(SessionKind::Race, 101.5, vec![me.clone()], 0));
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert_eq!(laps.len(), 1);
    assert_eq!(laps[0].lap, 2);
    assert_eq!(laps[0].time_s, Some(99.5));

    // Next crossing, the game keeps the old time: after the timeout the
    // crossings 100 s apart tell it.
    me.laps_completed = Some(3);
    st.ingest(frame(SessionKind::Race, 201.0, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 203.0, vec![me.clone()], 0));
    assert_eq!(
        st.laps(&LapsParams::default()).unwrap().laps.len(),
        1,
        "still waiting at 2 s"
    );
    st.ingest(frame(SessionKind::Race, 204.5, vec![me.clone()], 0));
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert_eq!(laps.len(), 2);
    assert_eq!(laps[1].time_s, Some(100.0));
    // A lap within a frame of the old one is the game's own time.
    me.laps_completed = Some(4);
    st.ingest(frame(SessionKind::Race, 300.6, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 304.0, vec![me.clone()], 0));
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert_eq!(laps[2].time_s, Some(99.5));
    me.laps_completed = Some(5);
    st.ingest(frame(SessionKind::Race, 400.31, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 404.0, vec![me.clone()], 0));
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert!((laps[3].time_s.unwrap() - 99.71).abs() < 1e-9, "{laps:?}");
}

#[test]
fn caution_laps_are_excluded_from_pace() {
    let mut me = car(0, 1, 1, 0.9);
    me.last_lap_s = None;
    let mut st = state();
    let mut t = 0.0;
    for (lap, time, yellow) in [(2, 100.0, false), (3, 130.0, true), (4, 102.0, false)] {
        t += time;
        let mut f = frame(SessionKind::Race, t - 1.0, vec![me.clone()], 0);
        if yellow {
            f.session.flags = vec![Flag::Caution];
        }
        st.ingest(f);
        me.laps_completed = Some(lap);
        me.last_lap_s = Some(time);
        st.ingest(frame(SessionKind::Race, t, vec![me.clone()], 0));
    }
    let r = st.laps(&LapsParams::default()).unwrap();
    assert_eq!(r.laps.len(), 3);
    assert!(r.laps[1].caution);
    assert!(!r.laps[1].is_clean());
    assert!((r.avg_clean_lap_s.unwrap() - 101.0).abs() < 1e-9);
    assert_eq!(r.best_lap_s, Some(100.0));
    let text = r.to_text();
    assert!(text.contains("caution"), "{text}");
}

#[test]
fn fuel_used_none_after_refuel() {
    let mut me = car(0, 1, 1, 0.9);
    let mut st = state();
    let mut f = frame(SessionKind::Race, 1.0, vec![me.clone()], 0);
    f.player.as_mut().unwrap().fuel_l = Some(10.0);
    st.ingest(f);
    me.laps_completed = Some(2);
    me.last_lap_s = Some(101.0);
    let mut f = frame(SessionKind::Race, 2.0, vec![me.clone()], 0);
    f.player.as_mut().unwrap().fuel_l = Some(8.0);
    st.ingest(f);
    me.laps_completed = Some(3);
    me.last_lap_s = Some(102.0);
    let mut f = frame(SessionKind::Race, 3.0, vec![me], 0);
    f.player.as_mut().unwrap().fuel_l = Some(40.0);
    st.ingest(f);
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert_eq!(laps[0].fuel_used_l, Some(2.0));
    assert_eq!(laps[1].fuel_used_l, None);
}

#[test]
fn session_change_resets_history_and_logs_events() {
    let mut me = car(0, 1, 1, 0.9);
    let mut st = state();
    st.ingest(frame(SessionKind::Practice, 1.0, vec![me.clone()], 0));
    me.laps_completed = Some(2);
    me.last_lap_s = Some(90.0);
    st.ingest(frame(SessionKind::Practice, 2.0, vec![me.clone()], 0));
    assert_eq!(st.laps(&LapsParams::default()).unwrap().laps.len(), 1);

    let mut f = frame(SessionKind::Race, 0.5, vec![car(0, 1, 0, 0.1)], 0);
    f.session.session_num = 1;
    f.session.phase = SessionPhase::GetInCar;
    st.ingest(f.clone());
    assert!(st.laps(&LapsParams::default()).unwrap().laps.is_empty());
    f.session.phase = SessionPhase::Racing;
    f.session.flags = vec![Flag::Green, Flag::Blue];
    st.ingest(f);
    let ev = st.event_log().last(20);
    assert!(ev.iter().any(|e| matches!(
        e.kind,
        EventKind::SessionChanged {
            session_num: 1,
            kind: SessionKind::Race
        }
    )));
    assert!(ev.iter().any(|e| matches!(
        e.kind,
        EventKind::PhaseChanged {
            to: SessionPhase::Racing,
            ..
        }
    )));
    assert!(
        ev.iter()
            .any(|e| matches!(e.kind, EventKind::FlagRaised { flag: Flag::Blue }))
    );
    let text = st.events(&EventsParams::default()).unwrap().to_text();
    assert!(text.contains("session: race"), "{text}");
    assert!(text.contains("session phase: racing"), "{text}");
}

#[test]
fn lap_counter_going_backwards_keeps_the_laps() {
    let mut me = car(0, 1, 1, 0.9);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![me.clone()], 0));
    me.laps_completed = Some(2);
    me.last_lap_s = Some(91.0);
    st.ingest(frame(SessionKind::Race, 2.0, vec![me.clone()], 0));
    assert_eq!(st.laps(&LapsParams::default()).unwrap().laps.len(), 1);
    me.laps_completed = Some(0);
    st.ingest(frame(SessionKind::Race, 3.0, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 4.0, vec![me.clone()], 0));
    assert_eq!(st.laps(&LapsParams::default()).unwrap().laps.len(), 1);
    // Counted from there on.
    me.laps_completed = Some(1);
    me.last_lap_s = Some(90.0);
    st.ingest(frame(SessionKind::Race, 5.0, vec![me], 0));
    let laps = st.laps(&LapsParams::default()).unwrap().laps;
    assert_eq!(laps.len(), 2);
    assert_eq!((laps[1].lap, laps[1].time_s), (1, Some(90.0)));
}

#[test]
fn laps_for_other_car_and_unknown_car() {
    let mut a = car(0, 1, 1, 0.9);
    let me = car(1, 2, 1, 0.8);
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![a.clone(), me.clone()],
        1,
    ));
    a.laps_completed = Some(2);
    a.last_lap_s = Some(95.0);
    st.ingest(frame(SessionKind::Race, 2.0, vec![a, me], 1));
    let r = st
        .laps(&LapsParams {
            car: Some("#10".into()),
            last: Some(5),
        })
        .unwrap();
    assert_eq!(r.car.unwrap().idx, 0);
    assert_eq!(r.laps.len(), 1);
    assert!(
        r.laps[0].fuel_used_l.is_none(),
        "fuel is tracked for the player only"
    );
    assert!(matches!(
        st.laps(&LapsParams {
            car: Some("77".into()),
            last: None
        }),
        Err(ApiError::NotFound(_))
    ));
}

#[test]
fn standings_top_and_around_without_player() {
    let cars: Vec<CarState> = (0..6).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    let mut f = frame(SessionKind::Race, 1.0, cars, 0);
    f.player_car_idx = None;
    let mut st = state();
    st.ingest(f);
    let top = st
        .standings(&StandingsParams {
            top: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(top.rows.len(), 2);
    assert_eq!(top.rows[0].car.position, Some(1));
    let around = st
        .standings(&StandingsParams {
            around: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(around.rows.len(), 3, "no player: first 2n+1 rows");
    // No player: brief still answers.
    let b = st.brief().unwrap();
    assert!(b.player.is_none() && b.ahead.is_none());
    assert!(b.fuel.is_some());
}

#[test]
fn gap_to_car_behind_by_number() {
    let mut a = car(0, 1, 5, 0.6);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 5, 0.5);
    me.gap_to_leader_s = Some(10.0);
    let mut c = car(2, 3, 5, 0.45);
    c.gap_to_leader_s = Some(15.5);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![a, me, c], 1));
    let g = st
        .gaps(&GapParams {
            car: Some("12".into()),
            window_s: None,
        })
        .unwrap();
    assert_eq!(g.target_is_ahead, Some(false));
    assert!((g.target.as_ref().unwrap().gap_s.unwrap() - 5.5).abs() < 1e-9);
    assert!(
        g.to_text().contains("target: P3 #12 Driver 2 -5.50s"),
        "{}",
        g.to_text()
    );
}

#[test]
fn laps_off_the_track_are_not_pace() {
    let mut me = car(0, 1, 1, 0.9);
    me.last_lap_s = None;
    let mut st = state();
    let mut t = 0.0;
    // (lap, time, off the track mid-lap, the game says the lap won't count)
    for (lap, time, off, invalid) in [
        (2, 100.0, false, false),
        (3, 95.0, true, false),
        (4, 96.0, false, true),
        (5, 102.0, false, false),
    ] {
        t += time;
        me.surface = if off {
            TrackSurface::OffTrack
        } else {
            TrackSurface::OnTrack
        };
        me.extra.lap_invalidated = Some(invalid);
        st.ingest(frame(SessionKind::Race, t - 2.0, vec![me.clone()], 0));
        me.surface = TrackSurface::OnTrack;
        st.ingest(frame(SessionKind::Race, t - 1.0, vec![me.clone()], 0));
        // Across the line the game clears its word only after a frame.
        me.laps_completed = Some(lap);
        me.last_lap_s = Some(time);
        st.ingest(frame(SessionKind::Race, t, vec![me.clone()], 0));
        me.extra.lap_invalidated = Some(false);
    }
    let r = st.laps(&LapsParams::default()).unwrap();
    let invalid: Vec<bool> = r.laps.iter().map(|l| l.invalid).collect();
    assert_eq!(invalid, [false, true, true, false]);
    assert_eq!(r.avg_clean_lap_s, Some(101.0));
    assert!(r.to_text().contains("off track"), "{}", r.to_text());
    let json = serde_json::to_value(&r.laps[0]).unwrap();
    assert!(json.get("invalid").is_none(), "{json}");
    // Kept with the session, and kept when an older record is merged in.
    let rec = SessionRecord::of(&st).unwrap();
    let text = rec.to_text();
    let off: Vec<&str> = text
        .lines()
        .filter(|l| l.ends_with(" | off track"))
        .collect();
    assert_eq!(off.len(), 2, "{text}");
    assert!(text.starts_with(&rec.line()), "{text}");
    let mut newer = rec.clone();
    for l in &mut newer.laps {
        l.invalid = false;
    }
    newer.merge_older(&rec);
    let merged: Vec<bool> = newer.laps.iter().map(|l| l.invalid).collect();
    assert_eq!(merged, [false, true, true, false]);
    let off: Vec<Event> = st
        .event_log()
        .last(50)
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::OffTrack { .. }))
        .collect();
    assert_eq!(off.len(), 1);
    assert_eq!(off[0].kind, EventKind::OffTrack { lap: Some(2) });
    assert_eq!(off[0].text, "off track (lap 2)");
}

#[test]
fn off_track_is_told_once_per_moment() {
    let me = car(0, 1, 1, 0.5);
    let mut st = state();
    // On, off, on, off again within 3 s: one; off 3 s after the first: two.
    for (t, off) in [
        (1.0, false),
        (2.0, true),
        (3.0, false),
        (4.9, true),
        (5.0, false),
        (5.1, true),
    ] {
        let mut c = me.clone();
        c.surface = if off {
            TrackSurface::OffTrack
        } else {
            TrackSurface::OnTrack
        };
        st.ingest(frame(SessionKind::Practice, t, vec![c], 0));
    }
    let times: Vec<f64> = st
        .event_log()
        .last(50)
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OffTrack { .. }))
        .map(|e| e.session_time_s)
        .collect();
    assert_eq!(times, [2.0, 5.1]);
}

#[test]
fn a_car_stopped_ahead_is_told_once_per_stop() {
    let mut st = state();
    let at = |t: f64, other_pct: f64, other_kmh: f64, me_kmh: f64| {
        let me = car(0, 2, 3, 0.5);
        let mut other = car(1, 1, 3, other_pct);
        other.extra.speed_mps = Some(other_kmh / 3.6);
        let mut f = frame(SessionKind::Race, t, vec![me, other], 0);
        f.session.track.as_mut().unwrap().length_m = Some(5000.0);
        f.player.as_mut().unwrap().speed_mps = Some(me_kmh / 3.6);
        f
    };
    let stopped = |st: &RaceState| -> Vec<EventKind> {
        st.event_log()
            .last(50)
            .into_iter()
            .filter(|e| matches!(e.kind, EventKind::StoppedAhead { .. }))
            .map(|e| e.kind)
            .collect()
    };
    // 0.6 of 5000 m: 500 m ahead, slower than 30 km/h, for a second.
    st.ingest(at(1.0, 0.6, 29.9, 150.0));
    st.ingest(at(1.9, 0.6, 29.9, 150.0));
    assert!(stopped(&st).is_empty(), "not for a second yet");
    st.ingest(at(2.0, 0.6, 29.9, 150.0));
    assert_eq!(
        stopped(&st),
        [EventKind::StoppedAhead {
            car_idx: 1,
            number: "11".into(),
            driver: "Driver 1".into(),
            ahead_m: 500.0,
        }]
    );
    let text = &st.event_log().last(1)[0].text;
    assert_eq!(text, "car stopped 500 m ahead: #11 Driver 1");
    // Creeping on at 49 km/h is still the same stop.
    st.ingest(at(3.0, 0.6, 49.0, 150.0));
    st.ingest(at(5.0, 0.6, 10.0, 150.0));
    st.ingest(at(6.0, 0.6, 10.0, 150.0));
    assert_eq!(stopped(&st).len(), 1);
    // Away at 50 km/h, then stopped again: told again.
    st.ingest(at(7.0, 0.6, 50.0, 150.0));
    st.ingest(at(8.0, 0.6, 10.0, 150.0));
    st.ingest(at(9.0, 0.6, 10.0, 150.0));
    assert_eq!(stopped(&st).len(), 2);
    // Ahead is from where the player is, anywhere on the lap.
    let mut st = state();
    for t in [1.0, 2.0] {
        let mut f = at(t, 0.3, 10.0, 150.0);
        f.cars[0].lap_dist_pct = Some(0.2);
        st.ingest(f);
    }
    assert!(
        matches!(stopped(&st)[..], [EventKind::StoppedAhead { ahead_m, .. }] if (ahead_m - 500.0).abs() < 1e-6),
        "{:?}",
        stopped(&st)
    );
    // As a live value: the nearest standing car ahead, wherever it is.
    let live = |f: Frame| {
        let mut st = state();
        st.ingest(f);
        st.live().unwrap().values.get("stopped_ahead_m").copied()
    };
    assert_eq!(live(at(1.0, 0.6, 29.9, 150.0)), Some(500.0));
    assert_eq!(live(at(1.0, 0.6, 30.0, 150.0)), None, "exactly 30 km/h");
    assert_eq!(live(at(1.0, 0.45, 10.0, 150.0)), None, "behind");
    assert_eq!(live(at(1.0, 0.5, 10.0, 150.0)), Some(0.0), "alongside");
    let mut f = at(1.0, 0.3, 10.0, 150.0);
    f.cars[0].lap_dist_pct = Some(0.2);
    assert_eq!(live(f), Some(500.0));
    for (pit, surface) in [
        (true, TrackSurface::OnTrack),
        (false, TrackSurface::NotInWorld),
        (false, TrackSurface::InPitStall),
    ] {
        let mut f = at(1.0, 0.6, 10.0, 150.0);
        f.cars[1].on_pit_road = pit;
        f.cars[1].surface = surface;
        assert_eq!(live(f), None, "{pit} {surface:?}");
    }
    let mut f = at(1.0, 0.6, 10.0, 150.0);
    f.cars[1].surface = TrackSurface::OffTrack;
    assert_eq!(live(f), Some(500.0), "in the gravel");
    let mut f = at(1.0, 0.6, 10.0, 150.0);
    f.cars[0].extra.speed_mps = Some(0.0);
    f.cars[1].lap_dist_pct = Some(0.9);
    assert_eq!(live(f), Some(2000.0), "not the player's own car");
    // Exactly 30 km/h is not standing.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        st.ingest(at(t, 0.6, 30.0, 150.0));
    }
    assert!(stopped(&st).is_empty());

    // Too far ahead, behind, or the player not driving: nothing.
    for (other_pct, me_kmh) in [(0.6201, 150.0), (0.45, 150.0), (0.6, 59.0)] {
        let mut st = state();
        st.ingest(at(1.0, other_pct, 10.0, me_kmh));
        st.ingest(at(2.0, other_pct, 10.0, me_kmh));
        assert!(stopped(&st).is_empty(), "{other_pct} {me_kmh}");
    }
    // In the pits it stands where it should.
    let mut st = state();
    for t in [1.0, 2.0] {
        let mut f = at(t, 0.6, 0.0, 150.0);
        f.cars[1].on_pit_road = true;
        st.ingest(f);
    }
    assert!(stopped(&st).is_empty());
}

fn field_events(st: &RaceState) -> Vec<serde_json::Value> {
    st.event_log()
        .last(50)
        .into_iter()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::DriverChanged { .. }
                    | EventKind::Retired { .. }
                    | EventKind::Pace { .. }
            )
        })
        .map(|e| serde_json::to_value(&e).unwrap())
        .collect()
}

#[test]
fn drivers_taking_over_and_cars_dropping_out() {
    let mut st = state();
    let mut cars = vec![car(0, 2, 3, 0.5), car(1, 1, 3, 0.6), car(5, 9, 3, 0.1)];
    for c in &mut cars {
        c.team = Some(format!("Team {}", c.idx));
        c.extra.retired = Some(false);
    }
    st.ingest(frame(SessionKind::Race, 1.0, cars.clone(), 0));
    // The car ahead changes driver; a car far down the order too.
    cars[1].driver = "Second".into();
    cars[2].driver = "Other".into();
    st.ingest(frame(SessionKind::Race, 2.0, cars.clone(), 0));
    // The car ahead drops out.
    cars[1].extra.retired = Some(true);
    cars[1].extra.out_reason = Some("Disconnected".into());
    cars[2].extra.retired = Some(true);
    st.ingest(frame(SessionKind::Race, 3.0, cars.clone(), 0));
    st.ingest(frame(SessionKind::Race, 4.0, cars.clone(), 0));
    let ev = field_events(&st);
    assert_eq!(ev.len(), 2, "{ev:?}");
    assert_eq!(ev[0]["type"], "driver_changed");
    assert_eq!(
        (&ev[0]["from"], &ev[0]["to"], &ev[0]["is_player"]),
        (
            &serde_json::json!("Driver 1"),
            &serde_json::json!("Second"),
            &serde_json::json!(false)
        )
    );
    assert_eq!(ev[0]["text"], "driver change #11: Driver 1 -> Second");
    assert_eq!(ev[1]["type"], "retired");
    assert_eq!(ev[1]["session_time_s"], 3.0, "told when it happens");
    assert_eq!(ev[1]["reason"], "Disconnected");
    assert_eq!(ev[1]["text"], "out: #11 Second (Disconnected)");

    // The car behind, not the leader; the leader, far ahead; the player.
    let mut st = state();
    let mut cars = vec![
        car(0, 5, 3, 0.5),
        car(1, 9, 3, 0.1),
        car(2, 6, 3, 0.4),
        car(3, 1, 3, 0.9),
    ];
    for c in &mut cars {
        c.extra.retired = Some(false);
    }
    st.ingest(frame(SessionKind::Race, 1.0, cars.clone(), 0));
    for c in &mut cars {
        c.extra.retired = Some(true);
    }
    st.ingest(frame(SessionKind::Race, 2.0, cars, 0));
    let out: Vec<(String, bool)> = field_events(&st)
        .iter()
        .map(|e| {
            (
                e["number"].as_str().unwrap().to_string(),
                e["is_player"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        out,
        [
            ("10".to_string(), true),
            ("12".to_string(), false),
            ("13".to_string(), false)
        ]
    );
    assert_eq!(field_events(&st)[0]["reason"], "out");

    // Another team in the slot: a new car, not a change of driver.
    let mut st = state();
    let mut cars = vec![car(0, 2, 3, 0.5), car(1, 1, 3, 0.6)];
    cars[1].team = Some("Team A".into());
    st.ingest(frame(SessionKind::Race, 1.0, cars.clone(), 0));
    cars[1].team = Some("Team B".into());
    cars[1].driver = "Someone else".into();
    st.ingest(frame(SessionKind::Race, 2.0, cars, 0));
    assert!(field_events(&st).is_empty());

    // Alone in a car, a new driver in the slot is a new car, not a change.
    let mut st = state();
    let mut solo = vec![car(0, 2, 3, 0.5), car(1, 1, 3, 0.6)];
    solo[1].team = Some("Driver 1".into());
    st.ingest(frame(SessionKind::Race, 1.0, solo.clone(), 0));
    solo[1].driver = "Newcomer".into();
    solo[1].team = Some("Newcomer".into());
    st.ingest(frame(SessionKind::Race, 2.0, solo, 0));
    assert!(field_events(&st).is_empty());
}

#[test]
fn pace_flags_of_the_player_are_told_when_given() {
    let mut st = state();
    let mut me = car(0, 5, 3, 0.5);
    st.ingest(frame(SessionKind::Race, 1.0, vec![me.clone()], 0));
    me.extra.pace_flags = vec!["free pass".into()];
    st.ingest(frame(SessionKind::Race, 2.0, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 3.0, vec![me.clone()], 0));
    me.extra.pace_flags = vec!["free pass".into(), "end of line".into()];
    st.ingest(frame(SessionKind::Race, 4.0, vec![me.clone()], 0));
    let ev = field_events(&st);
    let flags: Vec<&str> = ev.iter().map(|e| e["flag"].as_str().unwrap()).collect();
    assert_eq!(flags, ["free pass", "end of line"]);
    assert_eq!(ev[0]["type"], "pace");
    assert_eq!(ev[0]["text"], "pace: free pass");
}

#[test]
fn ratings_limits_and_the_pit_box_in_the_brief() {
    let mut st = state();
    let mut me = car(0, 2, 3, 0.95);
    me.rating = Some(2000);
    me.extra.license = Some("A 4.99".into());
    // Multi-class: the place in class counts.
    me.extra.grid_position = Some(9);
    me.extra.grid_class_position = Some(5);
    me.on_pit_road = true;
    let mut other = car(1, 1, 3, 0.6);
    other.rating = Some(2000);
    other.extra.laps_led = Some(3);
    let mut unrated = car(2, 3, 3, 0.4);
    unrated.rating = Some(0);
    unrated.extra.laps_led = Some(0);
    // Rated, but of another class: neither in the strength nor the place.
    let mut faster = car(3, 1, 3, 0.3);
    faster.class_id = Some(2);
    faster.class_position = Some(1);
    faster.rating = Some(5000);
    let mut f = frame(SessionKind::Race, 1.0, vec![me, other, unrated, faster], 0);
    f.session.incident_limit = Some(17);
    f.session.pace_mode = Some("double file restart".into());
    f.session.cautions = Some(2);
    f.session.caution_laps = Some(6);
    f.session.track.as_mut().unwrap().length_m = Some(4000.0);
    let p = f.player.as_mut().unwrap();
    p.incidents = Some(4);
    p.car.pit.stall_pct = Some(0.97);
    p.car.ffb = Some(0.5);
    st.ingest(f);
    let b = st.brief().unwrap();
    let s = b.session.as_ref().unwrap();
    assert_eq!(
        (s.sof, s.incident_limit, s.cautions),
        (Some(2000), Some(17), Some(2))
    );
    let me = b.player.as_ref().unwrap();
    // Two even drivers, second: (2 - 2 - 0.5 + 0.01) * 100 = -49.
    assert_eq!(me.rating_change, Some(-49.0));
    assert_eq!((me.rating, me.grid_position), (Some(2000), Some(5)));
    // 2 % of 4000 m to the box.
    assert_eq!(me.to_stall_m, Some(80.0));
    // Ahead however far along pit road; behind only up to 100 m past the
    // box. 3200 m: 100 m is 1/32 of the lap, exact in binary.
    let to_stall = |car_pct: f64, stall: f64| {
        let mut f = frame(SessionKind::Race, 1.0, vec![car(0, 1, 3, car_pct)], 0);
        f.cars[0].on_pit_road = true;
        f.session.track.as_mut().unwrap().length_m = Some(3200.0);
        f.player.as_mut().unwrap().car.pit.stall_pct = Some(stall);
        let mut st = state();
        st.ingest(f);
        st.brief().unwrap().player.unwrap().to_stall_m
    };
    assert_eq!(to_stall(0.25, 0.96875), Some(2300.0));
    assert_eq!(to_stall(0.96875, 0.03125), Some(200.0));
    assert_eq!(to_stall(0.015625, 0.0), Some(-50.0));
    assert_eq!(to_stall(0.03125, 0.0), Some(-100.0));
    assert_eq!(to_stall(0.046875, 0.0), Some(3050.0));
    let text = b.to_text();
    for want in [
        " | pacing: double file restart | 2 caution(s), 6 lap(s) | SOF 2000",
        " | 4x of 17x | iR 2000 A 4.99 (about -49 if it ended now) | started P5 | pit box in 80 m",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    let live = st.live().unwrap();
    assert_eq!(live.values.get("to_stall"), Some(&80.0));
    assert_eq!(live.values.get("incident_limit"), Some(&17.0));
    assert_eq!(live.values.get("rating_change"), Some(&-49.0));
    assert_eq!(live.values.get("start_lights"), Some(&0.0));
    assert_eq!(live.values.get("ffb"), Some(&50.0));
    let rows = st.standings(&StandingsParams::default()).unwrap();
    let text = rows.to_text();
    assert!(text.contains("| started P5 iR 2000 A 4.99\n"), "{text}");
    assert!(text.contains("| led 3 iR 2000\n"), "{text}");
    let row = rows.rows.iter().find(|r| r.car.idx == 2).unwrap();
    assert_eq!((row.rating, row.laps_led), (None, Some(0)));
    assert!(!text.contains(" led 0"), "{text}");
    // No caution yet: not told.
    let mut f = frame(SessionKind::Race, 1.5, vec![car(0, 1, 3, 0.5)], 0);
    f.session.cautions = Some(0);
    st.ingest(f);
    assert!(!st.brief().unwrap().to_text().contains("caution"));
    // Practice: no change of rating to tell; a rating of 0 is none.
    let mut f = frame(SessionKind::Practice, 2.0, vec![car(0, 1, 1, 0.5)], 0);
    f.cars[0].rating = Some(0);
    st.ingest(f);
    let me = st.brief().unwrap().player.unwrap();
    assert_eq!((me.rating_change, me.rating), (None, None));
}

#[test]
fn incidents_and_pit_events_for_player() {
    let mut me = car(0, 1, 1, 0.5);
    let mut st = state();
    let mut f = frame(SessionKind::Race, 1.0, vec![me.clone()], 0);
    f.player.as_mut().unwrap().incidents = Some(0);
    st.ingest(f);
    me.on_pit_road = true;
    let mut f = frame(SessionKind::Race, 2.0, vec![me.clone()], 0);
    f.player.as_mut().unwrap().incidents = Some(4);
    st.ingest(f);
    me.on_pit_road = false;
    st.ingest(frame(SessionKind::Race, 3.0, vec![me], 0));
    let ev = st.event_log().last(20);
    assert!(ev.iter().any(|e| matches!(
        e.kind,
        EventKind::Incident {
            added: 4,
            total: 4,
            ..
        }
    )));
    assert!(ev.iter().any(|e| e.text == "pit in: you"));
    assert!(ev.iter().any(|e| e.text == "pit out: you"));
    let entry = events_of(&st, &["pit_entry"]);
    assert_eq!(entry[0]["is_player"], true);
    assert_eq!(
        entry[0].get("is_leader"),
        None,
        "the player is not the leader"
    );
}

#[test]
fn disconnected_oneshot_meta_text() {
    let mut st = RaceState::new("iracing", SourceKind::Oneshot, Capabilities::default());
    st.ingest(frame(SessionKind::Race, 1.0, vec![car(0, 1, 1, 0.5)], 0));
    st.set_connected(false);
    let line = render::meta_line(&st.meta());
    assert!(line.contains("DISCONNECTED"), "{line}");
    assert!(line.contains("history=unavailable"), "{line}");
    assert!(line.starts_with("[iracing oneshot"));
    let r = RaceState::new("x", SourceKind::Replay, Capabilities::default());
    assert!(render::meta_line(&r.meta()).starts_with("[x replay"));
    assert!(r.meta().age_ms.is_none());
}

#[test]
fn empty_reports_have_text() {
    let st = state();
    assert!(
        st.standings(&StandingsParams::default())
            .unwrap()
            .to_text()
            .contains("no standings")
    );
    assert!(st.fuel().unwrap().to_text().contains("fuel: unavailable"));
    assert!(
        st.laps(&LapsParams::default())
            .unwrap()
            .to_text()
            .contains("no car")
    );
    assert!(
        st.events(&EventsParams::default())
            .unwrap()
            .to_text()
            .contains("no events")
    );
    assert!(st.snapshot().unwrap().frame.is_none());
    let g = st
        .gaps(&GapParams {
            car: Some("1".into()),
            window_s: None,
        })
        .unwrap();
    assert!(g.target.is_none());
}

#[test]
fn event_log_is_bounded_and_pages() {
    let mut log = EventLog::with_capacity(3);
    for i in 0..5 {
        log.push(
            i as f64,
            0,
            EventKind::Incident {
                added: 1,
                total: i,
                limit: None,
            },
            format!("e{i}"),
        );
    }
    assert_eq!(log.last_seq(), 5);
    let all = log.since(0, 100);
    assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 4, 5]);
    assert_eq!(log.since(3, 100).len(), 2);
    assert_eq!(log.since(0, 1)[0].seq, 5, "limit keeps newest");
    assert_eq!(render::event_to_text(&all[0]), "#3 t=0m02s e2");
}

#[test]
fn shared_state_delegates() {
    use std::sync::{Arc, RwLock};
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![car(0, 1, 1, 0.5)], 0));
    let shared: SharedState = Arc::new(RwLock::new(st));
    assert!(shared.brief().unwrap().session.is_some());
    assert_eq!(
        shared
            .standings(&StandingsParams::default())
            .unwrap()
            .rows
            .len(),
        1
    );
    assert!(shared.gaps(&GapParams::default()).is_ok());
    assert!(shared.fuel().unwrap().fuel.is_some());
    assert!(shared.laps(&LapsParams::default()).unwrap().car.is_some());
    assert!(shared.events(&EventsParams::default()).unwrap().last_seq > 0);
    assert!(shared.snapshot().unwrap().frame.is_some());
}

#[test]
fn brief_text_shows_session_details() {
    let mut me = car(0, 1, 4, 0.5);
    me.on_pit_road = true;
    let mut f = frame(SessionKind::Race, 1.0, vec![me], 0);
    f.session.laps_total = Some(20);
    f.session.laps_remaining = Some(16);
    f.session.time_remaining_s = Some(3725.0);
    f.session.track = Some(TrackInfo {
        name: "Spa".into(),
        config: Some("GP".into()),
        length_m: None,
        sectors: Vec::new(),
    });
    f.session.flags = vec![];
    f.player.as_mut().unwrap().incidents = Some(3);
    let mut st = state();
    st.ingest(f);
    let text = st.brief().unwrap().to_text();
    for want in [
        "@ Spa - GP",
        "lap 5/20",
        "16 laps left",
        "1h02m05s left",
        "flags: none",
        "3x",
        "ON PIT ROAD",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
}

// ---------------------------------------------------------------------------
// Exact-value tests added from cargo-mutants survivors.
// ---------------------------------------------------------------------------

#[test]
fn standings_intervals_and_lap_filters_are_exact() {
    let mut a = car(0, 1, 5, 0.6);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 5, 0.5);
    me.gap_to_leader_s = Some(2.5);
    me.last_lap_s = Some(0.0);
    me.best_lap_s = Some(-1.0);
    let mut c = car(2, 3, 5, 0.4);
    c.gap_to_leader_s = Some(6.0);
    let mut d = car(3, 4, 5, 0.3);
    d.gap_to_leader_s = None;
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![d, c, me, a], 1));
    let rows = st.standings(&StandingsParams::default()).unwrap().rows;
    let pos: Vec<u32> = rows.iter().map(|r| r.car.position.unwrap()).collect();
    assert_eq!(pos, vec![1, 2, 3, 4], "sorted by position");
    let ints: Vec<Option<f64>> = rows.iter().map(|r| r.interval_s).collect();
    assert_eq!(ints, vec![None, Some(2.5), Some(3.5), None]);
    assert_eq!(rows[1].last_lap_s, None, "zero lap time is 'no time'");
    assert_eq!(rows[1].best_lap_s, None);
    assert_eq!(rows[0].last_lap_s, Some(100.0));
    assert_eq!(rows[0].best_lap_s, Some(99.0));
    assert_eq!(rows.iter().filter(|r| r.is_player).count(), 1);
    assert!(rows[1].is_player);
}

#[test]
fn standings_player_detection_uses_flag_or_index() {
    // Adapter marks the player car but the frame has no player index.
    let mut me = car(1, 2, 5, 0.5);
    me.is_player = true;
    let mut f = frame(SessionKind::Race, 1.0, vec![car(0, 1, 5, 0.6), me], 1);
    f.player_car_idx = None;
    let mut st = state();
    st.ingest(f);
    let rows = st.standings(&StandingsParams::default()).unwrap().rows;
    assert_eq!(
        rows.iter().map(|r| r.is_player).collect::<Vec<_>>(),
        vec![false, true]
    );
}

#[test]
fn standings_around_without_player_keeps_2n_plus_1() {
    let cars: Vec<CarState> = (0..9).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    let mut f = frame(SessionKind::Race, 1.0, cars, 0);
    f.player_car_idx = None;
    let mut st = state();
    st.ingest(f);
    let r = st
        .standings(&StandingsParams {
            around: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.rows.len(), 5);
    let r = st
        .standings(&StandingsParams {
            around: Some(3),
            top: Some(1),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(r.rows.len(), 7, "around wins over top");
}

#[test]
fn standings_around_player_clamps_at_edges() {
    let cars: Vec<CarState> = (0..6).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    for (player, want) in [
        (0usize, vec![1, 2, 3]),
        (5, vec![4, 5, 6]),
        (2, vec![1, 2, 3, 4, 5]),
    ] {
        let mut st = state();
        st.ingest(frame(SessionKind::Race, 1.0, cars.clone(), player));
        let r = st
            .standings(&StandingsParams {
                around: Some(2),
                ..Default::default()
            })
            .unwrap();
        let pos: Vec<u32> = r.rows.iter().map(|r| r.car.position.unwrap()).collect();
        assert_eq!(pos, want, "player idx {player}");
    }
}

#[test]
fn target_direction_without_positions_uses_progress() {
    let mut st = state();
    let mk = |idx, laps, pct| {
        let mut c = car(idx, 1, laps, pct);
        c.position = None;
        c.class_position = None;
        c
    };
    // Same lap: further round is ahead.
    st.ingest(frame(
        SessionKind::Practice,
        1.0,
        vec![mk(0, 3, 0.2), mk(1, 3, 0.7), mk(2, 2, 0.9)],
        0,
    ));
    let ahead = |st: &RaceState, n: &str| {
        st.gaps(&GapParams {
            car: Some(n.into()),
            window_s: None,
        })
        .unwrap()
        .target_is_ahead
    };
    assert_eq!(ahead(&st, "11"), Some(true), "3.7 laps vs 3.2");
    // A lap less but further round the lap is still behind.
    assert_eq!(ahead(&st, "12"), Some(false), "2.9 laps vs 3.2");
    // Comparing with yourself is never 'ahead'.
    assert_eq!(ahead(&st, "10"), Some(false));
    // Missing lap data counts as zero progress.
    let mut none = mk(3, 0, 0.0);
    none.laps_completed = None;
    none.lap_dist_pct = None;
    st.ingest(frame(
        SessionKind::Practice,
        2.0,
        vec![mk(0, 0, 0.0), none],
        0,
    ));
    assert_eq!(ahead(&st, "13"), Some(false));
}

#[test]
fn target_direction_with_positions() {
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![car(0, 1, 3, 0.1), car(1, 2, 3, 0.9), car(2, 3, 3, 0.95)],
        1,
    ));
    let ahead = |n: &str| {
        st.gaps(&GapParams {
            car: Some(n.into()),
            window_s: None,
        })
        .unwrap()
        .target_is_ahead
    };
    // Position wins over track progress.
    assert_eq!(ahead("10"), Some(true));
    assert_eq!(ahead("12"), Some(false));
    assert_eq!(ahead("11"), Some(false), "self");
}

#[test]
fn set_source_and_frame_counter() {
    let mut st = state();
    assert_eq!(st.frames_ingested(), 0);
    st.set_source(
        "acc",
        Capabilities {
            fuel: true,
            ..Default::default()
        },
    );
    let m = st.meta();
    assert_eq!(m.game, "acc");
    assert!(m.capabilities.fuel && !m.capabilities.gaps);
    for i in 0..3 {
        st.ingest(frame(
            SessionKind::Race,
            i as f64,
            vec![car(0, 1, 1, 0.5)],
            0,
        ));
    }
    assert_eq!(st.frames_ingested(), 3);
}

#[test]
fn meta_age_is_time_since_ingest() {
    let mut st = state();
    st.ingest_at(
        frame(SessionKind::Race, 1.0, vec![car(0, 1, 1, 0.5)], 0),
        now_ms() - 1_000,
    );
    let age = st.meta().age_ms.unwrap();
    assert!((1_000..5_000).contains(&age), "{age}");
    // Clock skew never yields a negative age.
    st.ingest_at(
        frame(SessionKind::Race, 2.0, vec![car(0, 1, 1, 0.5)], 0),
        now_ms() + 60_000,
    );
    assert_eq!(st.meta().age_ms, Some(0));
}

#[test]
fn new_session_starts_clean() {
    let mut me = car(0, 2, 1, 0.9);
    me.class_position = Some(2);
    let mut st = state();
    let mut f = frame(SessionKind::Race, 1.0, vec![me.clone()], 0);
    f.player.as_mut().unwrap().incidents = Some(4);
    st.ingest(f);
    me.laps_completed = Some(2);
    me.last_lap_s = Some(90.0);
    st.ingest(frame(SessionKind::Race, 2.0, vec![me.clone()], 0));
    let before = st.event_log().last_seq();

    // Next session: same flags, different position, incident counter restarted.
    let mut me2 = car(0, 5, 0, 0.1);
    me2.class_position = Some(5);
    let mut f = frame(SessionKind::Race, 0.5, vec![me2.clone()], 0);
    f.session.session_num = 1;
    f.player.as_mut().unwrap().incidents = Some(1);
    st.ingest(f.clone());
    let new: Vec<EventKind> = st
        .event_log()
        .since(before, 100)
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert!(
        new.contains(&EventKind::FlagRaised { flag: Flag::Green }),
        "flags re-announced: {new:?}"
    );
    assert!(
        !new.iter()
            .any(|k| matches!(k, EventKind::PositionChanged { .. })),
        "{new:?}"
    );
    assert!(
        !new.iter().any(|k| matches!(k, EventKind::Incident { .. })),
        "{new:?}"
    );

    // First lap of the new session is not a personal best, even if slower than before.
    me2.laps_completed = Some(1);
    me2.last_lap_s = Some(95.0);
    f.cars = vec![me2.clone()];
    f.session.time_s = 1.0;
    st.ingest(f.clone());
    me2.laps_completed = Some(2);
    me2.last_lap_s = Some(94.0);
    f.cars = vec![me2];
    f.session.time_s = 2.0;
    st.ingest(f);
    let pbs: Vec<f64> = st
        .event_log()
        .since(before, 100)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::PersonalBest { time_s, .. } => Some(time_s),
            _ => None,
        })
        .collect();
    assert_eq!(pbs, vec![94.0]);
}

#[test]
fn pending_lap_timeout_boundary() {
    let mut me = car(0, 1, 1, 0.9);
    me.last_lap_s = Some(100.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 10.0, vec![me.clone()], 0));
    me.laps_completed = Some(2);
    st.ingest(frame(SessionKind::Race, 20.0, vec![me.clone()], 0));
    st.ingest(frame(SessionKind::Race, 23.0, vec![me.clone()], 0));
    assert!(
        st.laps(&LapsParams::default()).unwrap().laps.is_empty(),
        "exactly 3 s: still waiting"
    );
    st.ingest(frame(SessionKind::Race, 23.01, vec![me], 0));
    assert_eq!(st.laps(&LapsParams::default()).unwrap().laps.len(), 1);
}

fn lap_events(times: &[f64]) -> Vec<EventKind> {
    let mut me = car(0, 1, 0, 0.9);
    me.last_lap_s = None;
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 0.0, vec![me.clone()], 0));
    for (i, t) in times.iter().enumerate() {
        me.laps_completed = Some(i as i32 + 1);
        me.last_lap_s = Some(*t);
        st.ingest(frame(
            SessionKind::Race,
            (i + 1) as f64 * 100.0,
            vec![me.clone()],
            0,
        ));
    }
    st.event_log()
        .last(100)
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

#[test]
fn personal_best_threshold() {
    let pbs = |times: &[f64]| -> Vec<f64> {
        lap_events(times)
            .into_iter()
            .filter_map(|k| match k {
                EventKind::PersonalBest { time_s, .. } => Some(time_s),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        pbs(&[90.0]),
        Vec::<f64>::new(),
        "first lap is never announced"
    );
    assert_eq!(pbs(&[90.0, 89.9]), vec![89.9]);
    assert_eq!(
        pbs(&[90.0, 90.1, 89.9995]),
        Vec::<f64>::new(),
        "within 0.5 ms is not a new best"
    );
    assert_eq!(pbs(&[90.0, 89.999]), vec![89.999]);
    assert_eq!(pbs(&[90.0, 89.0, 89.5, 88.0]), vec![89.0, 88.0]);
    let laps: Vec<(i32, Option<f64>)> = lap_events(&[91.0, 92.0])
        .into_iter()
        .filter_map(|k| match k {
            EventKind::LapCompleted { lap, time_s, .. } => Some((lap, time_s)),
            _ => None,
        })
        .collect();
    assert_eq!(laps, vec![(1, Some(91.0)), (2, Some(92.0))]);
}

#[test]
fn gap_trend_is_exact() {
    // Car ahead: player gap to leader 10, 10.5, 11, 11.5 at successive lines;
    // the car ahead stays at 5 -> gap grows 0.5 s/lap.
    let mut st = state();
    let mut a = car(0, 1, 0, 0.95);
    a.gap_to_leader_s = Some(0.0);
    let mut b = car(1, 2, 0, 0.9);
    b.gap_to_leader_s = Some(5.0);
    let mut me = car(2, 3, 0, 0.8);
    for (lap, pg) in [(1, 10.0), (2, 10.5), (3, 11.0), (4, 11.5)] {
        me.gap_to_leader_s = Some(pg);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0 - 1.0,
            vec![a.clone(), b.clone(), me.clone()],
            2,
        ));
        me.laps_completed = Some(lap);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0,
            vec![a.clone(), b.clone(), me.clone()],
            2,
        ));
    }
    let g = st.brief().unwrap().ahead.unwrap();
    assert_eq!(g.car.idx, 1);
    assert!((g.gap_s.unwrap() - 6.5).abs() < 1e-9);
    assert!((g.trend_s_per_lap.unwrap() - 0.5).abs() < 1e-9, "{g:?}");
    // Not sampled outside races.
    let mut st = state();
    me.laps_completed = Some(0);
    st.ingest(frame(
        SessionKind::Practice,
        1.0,
        vec![a.clone(), b.clone(), me.clone()],
        2,
    ));
    me.laps_completed = Some(1);
    st.ingest(frame(SessionKind::Practice, 2.0, vec![a, b, me], 2));
    assert!(st.brief().unwrap().ahead.unwrap().trend_s_per_lap.is_none());
}

#[test]
fn position_change_events_are_exact() {
    let mut me = car(1, 3, 1, 0.5);
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![car(0, 1, 1, 0.6), me.clone()],
        1,
    ));
    me.position = Some(2);
    st.ingest(frame(
        SessionKind::Race,
        2.0,
        vec![car(0, 1, 1, 0.6), me.clone()],
        1,
    ));
    me.position = Some(2);
    st.ingest(frame(
        SessionKind::Race,
        3.0,
        vec![car(0, 1, 1, 0.6), me.clone()],
        1,
    ));
    me.position = None;
    st.ingest(frame(
        SessionKind::Race,
        4.0,
        vec![car(0, 1, 1, 0.6), me.clone()],
        1,
    ));
    me.position = Some(4);
    st.ingest(frame(
        SessionKind::Race,
        5.0,
        vec![car(0, 1, 1, 0.6), me],
        1,
    ));
    let texts: Vec<String> = st
        .event_log()
        .last(50)
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::PositionChanged { .. }))
        .map(|e| e.text)
        .collect();
    assert_eq!(
        texts,
        vec!["gained position: P3 -> P2", "lost position: P2 -> P4"]
    );
}

#[test]
fn incident_delta_is_exact() {
    let mut st = state();
    for (t, inc) in [(1.0, 2), (2.0, 2), (3.0, 5), (4.0, 4)] {
        let mut f = frame(SessionKind::Race, t, vec![car(0, 1, 1, 0.5)], 0);
        f.player.as_mut().unwrap().incidents = Some(inc);
        st.ingest(f);
    }
    let inc: Vec<(i32, i32, String)> = st
        .event_log()
        .last(50)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::Incident { added, total, .. } => Some((added, total, e.text)),
            _ => None,
        })
        .collect();
    assert_eq!(inc, vec![(3, 5, "incident +3x (total 5x)".to_string())]);
}

#[test]
fn the_incident_limit_is_told_with_the_points_where_there_is_one() {
    let told = |limit: Option<i32>| {
        let mut st = state();
        for (t, inc) in [(1.0, 8), (2.0, 12)] {
            let mut f = frame(SessionKind::Race, t, vec![car(0, 1, 1, 0.5)], 0);
            f.session.incident_limit = limit;
            f.player.as_mut().unwrap().incidents = Some(inc);
            st.ingest(f);
        }
        let e = st.event_log().last(1).pop().unwrap();
        (e.kind, e.text)
    };
    assert_eq!(
        told(Some(17)),
        (
            EventKind::Incident {
                added: 4,
                total: 12,
                limit: Some(17)
            },
            "incident +4x (total 12x of 17x)".to_string()
        )
    );
    // No limit, or an unlimited one (0): only the points.
    for limit in [None, Some(0)] {
        assert_eq!(
            told(limit),
            (
                EventKind::Incident {
                    added: 4,
                    total: 12,
                    limit: None
                },
                "incident +4x (total 12x)".to_string()
            ),
            "{limit:?}"
        );
    }
}

/// Which other cars' pit stops are reported.
fn pit_reported(cars: Vec<CarState>, player: usize, pitter: usize) -> bool {
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, cars.clone(), player));
    let mut cars = cars;
    cars.iter_mut()
        .find(|c| c.idx == pitter)
        .unwrap()
        .on_pit_road = true;
    st.ingest(frame(SessionKind::Race, 2.0, cars, player));
    st.event_log()
        .last(50)
        .iter()
        .any(|e| matches!(e.kind, EventKind::PitEntry { car_idx, .. } if car_idx == pitter))
}

#[test]
fn pit_events_only_for_neighbours() {
    let field: Vec<CarState> = (0..6).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    // Player P3 (idx 2): P1..P5 are within two places, P6 is not.
    for (pitter, want) in [(0, true), (1, true), (3, true), (4, true), (5, false)] {
        assert_eq!(
            pit_reported(field.clone(), 2, pitter),
            want,
            "pitter idx {pitter}"
        );
    }
    // Multi-class: an adjacent car of another class is not a neighbour; class
    // positions decide.
    let mut mc = field.clone();
    mc[3].class_id = Some(2);
    mc[3].class_position = Some(1);
    for (i, cp) in [(0, 1), (1, 2), (2, 3), (4, 4), (5, 5)] {
        mc[i].class_position = Some(cp);
    }
    assert!(!pit_reported(mc.clone(), 2, 3), "other class");
    assert!(
        pit_reported(mc.clone(), 2, 5),
        "class P5 is two places behind class P3"
    );
    assert!(pit_reported(mc, 2, 0));
    // Player without a position: nobody is a neighbour.
    let mut nopos = field;
    nopos[2].position = None;
    assert!(!pit_reported(nopos, 2, 1));
}

#[test]
fn track_name_with_empty_config() {
    let mut f = frame(SessionKind::Race, 1.0, vec![car(0, 1, 1, 0.5)], 0);
    f.session.track = Some(TrackInfo {
        name: "Oval".into(),
        config: Some(String::new()),
        length_m: None,
        sectors: Vec::new(),
    });
    let mut st = state();
    st.ingest(f);
    assert_eq!(
        st.brief().unwrap().session.unwrap().track.as_deref(),
        Some("Oval")
    );
}

#[test]
fn negative_time_behind_leader_falls_back() {
    let mut a = car(0, 1, 5, 0.5);
    a.gap_to_leader_s = Some(-1.0);
    let mut me = car(1, 2, 5, 0.4);
    me.gap_to_leader_s = Some(3.0);
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![a.clone(), me.clone()],
        1,
    ));
    assert_eq!(
        st.brief().unwrap().ahead.unwrap().mode,
        GapMode::TrackProgress
    );
    a.gap_to_leader_s = Some(0.0);
    me.gap_to_leader_s = Some(-0.5);
    st.ingest(frame(
        SessionKind::Race,
        2.0,
        vec![a.clone(), me.clone()],
        1,
    ));
    assert_eq!(
        st.brief().unwrap().ahead.unwrap().mode,
        GapMode::TrackProgress
    );
    me.gap_to_leader_s = Some(0.0);
    st.ingest(frame(SessionKind::Race, 3.0, vec![a, me], 1));
    let g = st.brief().unwrap().ahead.unwrap();
    assert_eq!(g.mode, GapMode::RaceTime, "zero is a valid time");
    assert_eq!(g.gap_s, Some(0.0));
}

// ---------------------------------------------------------------------------
// Second cargo-mutants pass.
// ---------------------------------------------------------------------------

#[test]
fn gap_trend_uses_last_four_samples() {
    // Gap to the car ahead (magnitude) at successive lines: 0,0,0,1,3,6.
    // Last 4 samples (laps 3..6) -> (6 - 0) / 3 = 2.0 s/lap.
    let mut st = state();
    let mut a = car(0, 1, 0, 0.95);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 0, 0.8);
    for (lap, g) in [(1, 0.0), (2, 0.0), (3, 0.0), (4, 1.0), (5, 3.0), (6, 6.0)] {
        me.gap_to_leader_s = Some(g);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0 - 1.0,
            vec![a.clone(), me.clone()],
            1,
        ));
        me.laps_completed = Some(lap);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0,
            vec![a.clone(), me.clone()],
            1,
        ));
    }
    let t = st.brief().unwrap().ahead.unwrap().trend_s_per_lap.unwrap();
    assert!((t - 2.0).abs() < 1e-9, "{t}");
}

#[test]
fn last_lap_delta_is_their_minus_ours() {
    let mut a = car(0, 1, 5, 0.6);
    a.last_lap_s = Some(101.5);
    let mut me = car(1, 2, 5, 0.5);
    me.last_lap_s = Some(100.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![a, me], 1));
    let g = st.brief().unwrap().ahead.unwrap();
    assert_eq!(g.last_lap_delta_s, Some(1.5));
    assert_eq!(g.their_last_lap_s, Some(101.5));
}

#[test]
fn nearby_geometry_is_exact() {
    // Player at 0.3, car at 0.35 on the same lap: 5 s ahead (100 s lap).
    let mut me = car(0, 1, 4, 0.3);
    me.last_lap_s = Some(100.0);
    let st_for = |me: &CarState, others: Vec<CarState>, window: f64| {
        let mut cars = vec![me.clone()];
        cars.extend(others);
        let mut st = state();
        st.ingest(frame(SessionKind::Race, 1.0, cars, 0));
        st.gaps(&GapParams {
            car: None,
            window_s: Some(window),
        })
        .unwrap()
        .nearby
    };
    let n = st_for(&me, vec![car(1, 2, 4, 0.35)], 10.0);
    assert_eq!(n.len(), 1);
    assert!((n[0].rel_s - 5.0).abs() < 1e-9, "{}", n[0].rel_s);
    assert_eq!(n[0].lap_diff, 0);
    // 0.4 lap ahead on the same lap is not a lap difference.
    let n = st_for(&me, vec![car(1, 2, 4, 0.7)], 50.0);
    assert!((n[0].rel_s - 40.0).abs() < 1e-9);
    assert_eq!(n[0].lap_diff, 0);
    // Exactly on the window edge is included (0.25 lap = 25 s).
    me.lap_dist_pct = Some(0.5);
    let n = st_for(&me, vec![car(1, 2, 4, 0.75)], 25.0);
    assert_eq!(n.len(), 1);
    // Behind across the line: player 0.05, car 0.95 of the previous lap.
    me.lap_dist_pct = Some(0.05);
    me.laps_completed = Some(4);
    let n = st_for(&me, vec![car(1, 2, 3, 0.95)], 20.0);
    assert!((n[0].rel_s + 10.0).abs() < 1e-9, "{}", n[0].rel_s);
    assert_eq!(
        n[0].lap_diff, 0,
        "same race lap, just behind across the line"
    );
}

#[test]
fn fuel_average_excludes_pit_and_caution_laps() {
    let mut me = car(0, 1, 1, 0.9);
    let mut st = state();
    let mut fuel = 50.0;
    let mut t = 0.0;
    let mut f = frame(SessionKind::Race, t, vec![me.clone()], 0);
    f.player.as_mut().unwrap().fuel_l = Some(fuel);
    st.ingest(f);
    // (used, pit, caution)
    for (lap, (used, pit, caution)) in [
        (2.0, false, false),
        (9.0, true, false),
        (7.0, false, true),
        (3.0, false, false),
    ]
    .into_iter()
    .enumerate()
    {
        t += 50.0;
        me.on_pit_road = pit;
        let mut f = frame(SessionKind::Race, t, vec![me.clone()], 0);
        if caution {
            f.session.flags = vec![Flag::Yellow];
        }
        f.player.as_mut().unwrap().fuel_l = Some(fuel);
        st.ingest(f);
        t += 50.0;
        fuel -= used;
        me.on_pit_road = false;
        me.laps_completed = Some(lap as i32 + 2);
        me.last_lap_s = Some(100.0 + lap as f64);
        let mut f = frame(SessionKind::Race, t, vec![me.clone()], 0);
        f.player.as_mut().unwrap().fuel_l = Some(fuel);
        st.ingest(f);
    }
    let fi = st.fuel().unwrap().fuel.unwrap();
    assert_eq!(fi.laps_sampled, 2);
    assert!((fi.per_lap_l.unwrap() - 2.5).abs() < 1e-9, "{fi:?}");
}

#[test]
fn margin_is_half_a_lap_on_top_of_shortfall() {
    let me = car(0, 1, 2, 0.25);
    let mut f = frame(SessionKind::Race, 10.0, vec![me], 0);
    f.session.laps_remaining = Some(5);
    let p = f.player.as_mut().unwrap();
    p.fuel_l = Some(5.0);
    p.fuel_use_lph = Some(72.0); // 2 L / 100 s lap
    let mut st = state();
    st.ingest(f);
    let fi = st.fuel().unwrap().fuel.unwrap();
    assert!((fi.laps_to_finish.unwrap() - 4.75).abs() < 1e-9);
    assert!((fi.to_finish_l.unwrap() - 4.5).abs() < 1e-9);
    assert!((fi.add_with_margin_l.unwrap() - 5.5).abs() < 1e-9);
    assert_eq!(
        fi.last_lap_on_fuel,
        Some(4),
        "0.25 + 2.5 laps of fuel -> 2 more full laps"
    );
    // One stop at 2 L a lap; none at 5 L over 4.75 laps.
    assert_eq!(fi.stops_needed, Some(1));
    assert_eq!(fi.save_target_l, Some(5.0 / 4.75));
    assert_eq!(fi.saving(), None, "a fifth less is too much");
    let no_use = FuelInfo {
        per_lap_l: Some(0.0),
        ..fi.clone()
    };
    assert_eq!(no_use.saving(), None, "no fuel a lap: nothing to save");
    // A tank of no size is not known: one stop assumed.
    let mut f = frame(SessionKind::Race, 10.0, vec![car(0, 1, 2, 0.25)], 0);
    f.session.laps_remaining = Some(5);
    let p = f.player.as_mut().unwrap();
    (p.fuel_l, p.fuel_use_lph, p.fuel_capacity_l) = (Some(5.0), Some(72.0), Some(0.0));
    let mut st = state();
    st.ingest(f);
    assert_eq!(st.fuel().unwrap().fuel.unwrap().stops_needed, Some(1));
    // A 2 L tank: 4.5 L short is three fills; two at 9 L over 4.75 laps.
    let mut f = frame(SessionKind::Race, 10.0, vec![car(0, 1, 2, 0.25)], 0);
    f.session.laps_remaining = Some(5);
    let p = f.player.as_mut().unwrap();
    (p.fuel_l, p.fuel_use_lph, p.fuel_capacity_l) = (Some(5.0), Some(72.0), Some(2.0));
    let mut st = state();
    st.ingest(f.clone());
    let fi = st.fuel().unwrap().fuel.unwrap();
    assert_eq!(fi.stops_needed, Some(3));
    assert_eq!(fi.save_target_l, Some(9.0 / 4.75));
    assert!((fi.saving().unwrap() - (1.0 - 9.0 / 9.5)).abs() < 1e-12);
    // Exactly a full tank short is one stop; enough is none and no target.
    f.player.as_mut().unwrap().fuel_capacity_l = Some(4.5);
    let mut st = state();
    st.ingest(f.clone());
    assert_eq!(st.fuel().unwrap().fuel.unwrap().stops_needed, Some(1));
    f.player.as_mut().unwrap().fuel_l = Some(9.5);
    let mut st = state();
    st.ingest(f);
    let fi = st.fuel().unwrap().fuel.unwrap();
    assert_eq!((fi.stops_needed, fi.save_target_l), (Some(0), None));
}

#[test]
fn timed_race_remaining_time_bounds() {
    let laps_for = |remain: f64| {
        let me = car(0, 1, 2, 0.0);
        let mut f = frame(SessionKind::Race, 10.0, vec![me], 0);
        f.session.time_remaining_s = Some(remain);
        f.player.as_mut().unwrap().fuel_use_lph = Some(36.0);
        let mut st = state();
        st.ingest(f);
        st.fuel().unwrap().fuel.unwrap().laps_to_finish
    };
    let week = 7.0 * 24.0 * 3600.0;
    assert_eq!(laps_for(week), None, "a week means unlimited");
    assert_eq!(laps_for(week - 100.0), Some(6047.0));
    assert_eq!(laps_for(-1.0), None);
    assert_eq!(laps_for(0.0), Some(0.0));
    assert_eq!(laps_for(250.0), Some(3.0));
}

#[test]
fn zero_best_lap_is_no_best() {
    let mut me = car(0, 1, 1, 0.5);
    me.best_lap_s = Some(0.0);
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, vec![me], 0));
    assert_eq!(
        st.standings(&StandingsParams::default()).unwrap().rows[0].best_lap_s,
        None
    );
}

/// Frames of a race in the rain: precipitation `rain(t)` every 5 s.
fn rainy(st: &mut RaceState, until: f64, rain: impl Fn(f64) -> f64) {
    let mut t = 0.0;
    while t <= until {
        let mut f = frame(SessionKind::Race, t, vec![car(0, 1, 1, 0.5)], 0);
        f.weather = Some(vr_core::Weather {
            precipitation: Some(rain(t)),
            wetness: Some(vr_core::Wetness::LightlyWet),
            ..Default::default()
        });
        st.ingest_at(f, 0);
        t += 5.0;
    }
}

#[test]
fn rain_trend_needs_two_minutes_and_a_clear_change() {
    use vr_engine::RainDirection::{Easing, Rising, Steady};
    let trend = |until: f64, per_min: f64| {
        let mut st = state();
        rainy(&mut st, until, |t| 0.3 + per_min * t / 60.0);
        st.rain_trend()
            .map(|t| (t.direction, (t.per_min * 1000.0).round() / 1000.0))
    };
    // Not two minutes of it yet (0.9 × 120 s is the least).
    assert_eq!(trend(100.0, 0.05), None);
    assert_eq!(trend(110.0, 0.05), Some((Rising, 0.05)));
    assert_eq!(trend(600.0, 0.05), Some((Rising, 0.05)));
    assert_eq!(trend(600.0, -0.05), Some((Easing, -0.05)));
    // Under 1 %/min is steady; just over it is not.
    assert_eq!(trend(600.0, 0.0099).map(|t| t.0), Some(Steady));
    assert_eq!(trend(600.0, -0.0099).map(|t| t.0), Some(Steady));
    assert_eq!(trend(600.0, 0.0101).map(|t| t.0), Some(Rising));
    assert_eq!(trend(600.0, -0.0101).map(|t| t.0), Some(Easing));
    // Without rain data there is no trend, and the brief says so.
    let st = state();
    assert_eq!(st.rain_trend(), None);
    let mut st = state();
    rainy(&mut st, 300.0, |t| 0.1 + 0.03 * t / 60.0);
    let text = st.brief().unwrap().to_text();
    assert!(
        text.contains("weather: lightly wet (rain 25%, rising 3%/min)"),
        "{text}"
    );
}

/// The gap calls of a race: (player lap, kind, number, gap, trend) of each.
fn gap_calls(ahead: &[f64], behind: &[f64]) -> Vec<(i32, String, String, f64, f64)> {
    gap_calls_with(ahead, behind, 0, None)
}

/// As `gap_calls`, with the car behind `down` laps down.
fn gap_calls_down(
    ahead: &[f64],
    behind: &[f64],
    down: i32,
) -> Vec<(i32, String, String, f64, f64)> {
    gap_calls_with(ahead, behind, down, None)
}

/// As `gap_calls`, with the car behind `down` laps down and, from lap
/// `swap_at`, another car (#13, as fast as the first) ahead in its place.
fn gap_calls_with(
    ahead: &[f64],
    behind: &[f64],
    down: i32,
    swap_at: Option<i32>,
) -> Vec<(i32, String, String, f64, f64)> {
    let mut st = state();
    let mut a = car(0, 1, 0, 0.95);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 0, 0.8);
    let mut b = car(2, 3, 0, 0.7);
    let mut x = car(3, 4, 0, 0.95);
    x.gap_to_leader_s = Some(0.0);
    for (i, (ga, gb)) in ahead.iter().zip(behind).enumerate() {
        let lap = i as i32 + 1;
        if swap_at == Some(lap) {
            (a.position, x.position) = (x.position, a.position);
            (a.class_position, x.class_position) = (x.class_position, a.class_position);
        }
        me.gap_to_leader_s = Some(*ga);
        b.gap_to_leader_s = Some(ga + gb);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0 - 1.0,
            vec![a.clone(), me.clone(), b.clone(), x.clone()],
            1,
        ));
        me.laps_completed = Some(lap);
        // All on the same lap.
        a.laps_completed = Some(lap);
        b.laps_completed = Some(lap - down);
        x.laps_completed = Some(lap);
        st.ingest(frame(
            SessionKind::Race,
            lap as f64 * 100.0,
            vec![a.clone(), me.clone(), b.clone(), x.clone()],
            1,
        ));
    }
    st.event_log()
        .last(500)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::GapTrend {
                number,
                kind,
                gap_s,
                trend_s_per_lap,
                ..
            } => Some((
                e.session_time_s as i32 / 100,
                kind,
                number,
                (gap_s * 100.0).round() / 100.0,
                (trend_s_per_lap * 100.0).round() / 100.0,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn closing_in_and_being_caught_are_told_every_few_laps() {
    // Closing on the leader 0.3 s a lap from 3 s; the car behind steady.
    let ahead: Vec<f64> = (0..8).map(|k| 3.0 - 0.3 * f64::from(k)).collect();
    let calls = gap_calls(&ahead, &[2.0; 8]);
    let c = |lap, gap| (lap, "catching".to_string(), "10".to_string(), gap, -0.3);
    // First at the second line (a trend needs two), then every three laps.
    assert_eq!(calls, vec![c(2, 2.7), c(5, 1.8), c(8, 0.9)]);

    // The car behind closing 0.1 s a lap: told; 0.09: not.
    let calls = gap_calls(&[10.0; 3], &[3.0, 2.9, 2.8]);
    assert_eq!(calls, vec![(2, "caught".into(), "12".into(), 2.9, -0.1)]);
    assert!(gap_calls(&[10.0; 3], &[3.0, 2.91, 2.82]).is_empty());
    // A new car ahead is told at once, not after the last one's laps.
    let calls = gap_calls_with(&ahead, &[2.0; 8], 0, Some(3));
    let x = |lap, gap| (lap, "catching".to_string(), "13".to_string(), gap, -0.3);
    assert_eq!(
        calls,
        vec![c(2, 2.7), x(3, 2.4), x(6, 1.5)],
        "the new car every three laps from its first"
    );
    // A car a lap down is no fight for the place.
    assert!(gap_calls_down(&[10.0; 3], &[3.0, 2.9, 2.8], 1).is_empty());
    // Dropping it 0.2 s a lap, within 3 s: told; from further back: not.
    let calls = gap_calls(&[10.0; 2], &[2.8, 3.0]);
    assert_eq!(
        calls,
        vec![(2, "pulling_away".into(), "12".into(), 3.0, 0.2)]
    );
    assert!(gap_calls(&[10.0; 2], &[2.9, 3.1]).is_empty());
    assert!(gap_calls(&[10.0; 2], &[2.8, 2.99]).is_empty());
    // Ahead: within 5 s only.
    assert_eq!(gap_calls(&[5.3, 5.0], &[9.0; 2]).len(), 1);
    assert!(gap_calls(&[5.4, 5.1], &[9.0; 2]).is_empty());
}

/// The text of the latest rival event.
fn last_rival(st: &RaceState) -> String {
    st.event_log()
        .last(50)
        .into_iter()
        .rev()
        .find(|e| matches!(e.kind, EventKind::Rival { .. }))
        .map(|e| e.text.clone())
        .unwrap_or_default()
}

/// The rival events told: (lap, number, gap, laps, trend).
fn rival_calls(st: &RaceState) -> Vec<(i32, String, f64, i32, Option<f64>)> {
    st.event_log()
        .last(500)
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::Rival {
                number,
                gap_s,
                laps,
                trend_s_per_lap,
                ..
            } => Some((
                e.session_time_s as i32 / 100,
                number,
                (gap_s * 100.0).round() / 100.0,
                laps,
                trend_s_per_lap.map(|t| (t * 100.0).round() / 100.0),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_rival_is_named_then_followed_lap_by_lap() {
    let mut st = state();
    let rival = |car: &str| RivalParams {
        car: Some(car.into()),
    };
    // Before the race is seen any name is kept.
    let r = st.set_rival(&rival(" 10 ")).unwrap();
    assert_eq!((r.spec.as_deref(), &r.car), (Some("10"), &None));
    assert_eq!(r.to_text(), "rival `10`: not in the race now\n");

    let mut a = car(0, 1, 0, 0.95);
    a.gap_to_leader_s = Some(0.0);
    let mut me = car(1, 2, 0, 0.8);
    let mut b = car(2, 3, 0, 0.7);
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![a.clone(), me.clone(), b.clone()],
        1,
    ));

    // A car not there, or the player: refused, the rival kept.
    let err = st.set_rival(&rival("99")).unwrap_err();
    assert_eq!(
        err.to_string(),
        ApiError::NotFound("car #99".into()).to_string()
    );
    let err = st.set_rival(&rival("me")).unwrap_err();
    assert_eq!(err.to_string(), "the rival cannot be you");
    assert_eq!(st.rival_report().spec.as_deref(), Some("10"));
    let r = st.set_rival(&rival("behind")).unwrap();
    assert_eq!(r.to_text(), "rival `behind`: #12 Driver 2\n");
    st.set_rival(&rival("10")).unwrap();
    assert_eq!(st.rival_report().to_text(), "rival `10`: #10 Driver 0\n");

    // Closing on the leader 0.2 s a lap; the car behind 1.5 s back.
    for (lap, gap) in [(1, 3.0), (2, 2.8), (3, 2.6)] {
        me.gap_to_leader_s = Some(gap);
        b.gap_to_leader_s = Some(gap + 1.5);
        for c in [&mut a, &mut me, &mut b] {
            c.laps_completed = Some(lap);
        }
        let t = f64::from(lap) * 100.0;
        st.ingest(frame(
            SessionKind::Race,
            t,
            vec![a.clone(), me.clone(), b.clone()],
            1,
        ));
    }
    let n = || "10".to_string();
    assert_eq!(
        rival_calls(&st),
        vec![
            (1, n(), 3.0, 0, None),
            (2, n(), 2.8, 0, Some(-0.2)),
            (3, n(), 2.6, 0, Some(-0.2)),
        ]
    );
    let v = st.live().unwrap().values;
    let got: Vec<(&str, f64)> = v
        .iter()
        .filter(|(k, _)| k.starts_with("rival_"))
        .map(|(k, x)| (k.as_str(), *x))
        .collect();
    assert_eq!(
        got,
        vec![
            ("rival_gap", 2.6),
            ("rival_lap_delta", 0.0),
            ("rival_laps", 0.0),
            ("rival_last_lap", 100.0),
            ("rival_pit", 0.0),
            ("rival_position", 1.0),
            ("rival_trend", -0.2),
        ]
    );

    let texts: Vec<String> = st
        .event_log()
        .last(500)
        .into_iter()
        .filter(|e| matches!(e.kind, EventKind::Rival { .. }))
        .map(|e| e.text.clone())
        .collect();
    assert_eq!(texts[0], "rival #10 Driver 0 3.0s ahead");
    assert_eq!(texts[2], "rival #10 Driver 0 2.6s ahead, -0.20s/lap");

    // Behind: a negative gap, told as behind.
    st.set_rival(&rival("12")).unwrap();
    assert_eq!(st.live().unwrap().values["rival_gap"], -1.5);
    for c in [&mut a, &mut me, &mut b] {
        c.laps_completed = Some(4);
    }
    st.ingest(frame(
        SessionKind::Race,
        400.0,
        vec![a.clone(), me.clone(), b.clone()],
        1,
    ));
    let last = st.event_log().last(1)[0].clone();
    assert!(
        last.text.starts_with("rival #12 Driver 2 1.5s behind, "),
        "{}",
        last.text
    );
    // Shown at the same place: not ahead.
    let mut level = b.clone();
    level.position = me.position;
    let v = {
        let mut st = state();
        st.ingest(frame(
            SessionKind::Race,
            1.0,
            vec![a.clone(), me.clone(), level],
            1,
        ));
        st.set_rival(&rival("12")).unwrap();
        st.live().unwrap().values
    };
    assert_eq!(v["rival_gap"], -1.5);

    // Stopped: no values, no more calls.
    for off in [
        RivalParams { car: None },
        rival(""),
        rival("OFF"),
        rival("none"),
    ] {
        st.set_rival(&rival("10")).unwrap();
        let r = st.set_rival(&off).unwrap();
        assert_eq!(r.spec, None);
        assert_eq!(r.to_text(), "no rival followed\n");
    }
    assert!(!st.live().unwrap().values.contains_key("rival_gap"));
    for c in [&mut a, &mut me, &mut b] {
        c.laps_completed = Some(5);
    }
    st.ingest(frame(
        SessionKind::Race,
        500.0,
        vec![a.clone(), me.clone(), b.clone()],
        1,
    ));
    assert_eq!(rival_calls(&st).len(), 4);

    // Dead level ahead, and a lap down behind: the side and the laps told.
    let mut st = state();
    st.set_rival(&rival("12")).unwrap();
    let (mut a2, mut me2, mut b2) = (car(0, 1, 0, 0.9), car(1, 2, 0, 0.8), car(2, 3, 0, 0.7));
    a2.gap_to_leader_s = Some(0.0);
    me2.gap_to_leader_s = Some(3.0);
    b2.gap_to_leader_s = Some(3.0);
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![a2.clone(), me2.clone(), b2.clone()],
        1,
    ));
    me2.laps_completed = Some(1);
    b2.laps_completed = Some(1);
    st.ingest(frame(
        SessionKind::Race,
        100.0,
        vec![a2.clone(), me2.clone(), b2.clone()],
        1,
    ));
    assert_eq!(last_rival(&st), "rival #12 Driver 2 0.0s behind");
    st.set_rival(&rival("10")).unwrap();
    me2.gap_to_leader_s = Some(0.0);
    me2.laps_completed = Some(2);
    b2.laps_completed = Some(2);
    a2.laps_completed = Some(2);
    st.ingest(frame(
        SessionKind::Race,
        200.0,
        vec![a2.clone(), me2.clone(), b2.clone()],
        1,
    ));
    assert_eq!(last_rival(&st), "rival #10 Driver 0 0.0s ahead, -3.00s/lap");
    st.set_rival(&rival("12")).unwrap();
    b2.gap_to_leader_s = Some(100.0);
    me2.laps_completed = Some(3);
    a2.laps_completed = Some(3);
    st.ingest(frame(
        SessionKind::Race,
        300.0,
        vec![a2.clone(), me2.clone(), b2.clone()],
        1,
    ));
    let text = last_rival(&st);
    assert!(
        text.starts_with("rival #12 Driver 2 100.0s behind (1 lap(s))"),
        "{text}"
    );

    // Named before the race, then the player's own car: nothing followed.
    let mut st = state();
    st.set_rival(&rival("11")).unwrap();
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![a.clone(), me.clone(), b.clone()],
        1,
    ));
    assert!(!st.live().unwrap().values.contains_key("rival_gap"));
    assert_eq!(st.rival_report().car, None);

    // In practice the gap is a best-lap difference, not track separation:
    // no side, no laps, no trend; the rest still told.
    let mut st = state();
    st.set_rival(&rival("12")).unwrap();
    let mut b = b.clone();
    b.best_lap_s = Some(100.0);
    b.last_lap_s = Some(101.0);
    for t in [1.0, 2.0] {
        st.ingest(frame(
            SessionKind::Practice,
            t,
            vec![a.clone(), me.clone(), b.clone()],
            1,
        ));
    }
    let v = st.live().unwrap().values;
    for k in ["rival_gap", "rival_laps", "rival_trend"] {
        assert!(!v.contains_key(k), "{k}");
    }
    assert_eq!(v["rival_position"], 3.0);
    assert_eq!(v["rival_last_lap"], 101.0);
    assert_eq!(st.rival_report().to_text(), "rival `12`: #12 Driver 2\n");
}

/// The events of these types in the log, as JSON.
fn events_of(st: &RaceState, types: &[&str]) -> Vec<serde_json::Value> {
    st.event_log()
        .last(200)
        .into_iter()
        .map(|e| serde_json::to_value(&e).unwrap())
        .filter(|e| types.contains(&e["type"].as_str().unwrap()))
        .collect()
}

/// The mandatory stop calls of these frames: (time, laps done, made).
fn mandatory_calls(
    kind: SessionKind,
    w: PitWindow,
    frames: &[(f64, i32, Option<bool>)],
) -> Vec<String> {
    let mut st = state();
    for &(t, lap, done) in frames {
        let mut f = frame(kind, t, vec![car(0, 1, lap, 0.5)], 0);
        let pit = &mut f.player.as_mut().unwrap().car.pit;
        (pit.window, pit.mandatory_done) = (Some(w), done);
        st.ingest(f);
    }
    events_of(&st, &["mandatory_stop"])
        .iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_mandatory_stop_is_told_in_races_from_its_window() {
    let laps = PitWindow {
        from: 2.0,
        to: 3.0,
        unit: WindowUnit::Lap,
    };
    let no = Some(false);
    let through = [(0.0, 2, no), (10.0, 3, no), (20.0, 4, no), (30.0, 4, no)];
    assert_eq!(
        mandatory_calls(SessionKind::Race, laps, &through),
        ["closing", "missed"]
    );
    assert!(mandatory_calls(SessionKind::Practice, laps, &through).is_empty());
    // Not told whether made at first: told closing once it is.
    assert_eq!(
        mandatory_calls(SessionKind::Race, laps, &[(0.0, 1, None), (10.0, 2, no)]),
        ["closing"]
    );
    // In minutes: the window's last second is still in it.
    let mins = PitWindow {
        from: 1.0,
        to: 2.0,
        unit: WindowUnit::Minute,
    };
    assert_eq!(
        mandatory_calls(
            SessionKind::Race,
            mins,
            &[(60.0, 2, no), (120.0, 2, no), (125.0, 2, no)]
        ),
        ["closing"]
    );
    assert_eq!(
        mandatory_calls(
            SessionKind::Race,
            mins,
            &[
                (60.0, 2, no),
                (120.0, 2, no),
                (120.1, 2, no),
                (125.1, 2, no)
            ]
        ),
        ["closing", "missed"]
    );
    // The clock went back a little (not a restart) while the window was
    // closed: counted from then.
    let missed = |end: f64| {
        let back = [(0.0, 1, no), (100.0, 3, no), (97.0, 3, no), (end, 3, no)];
        mandatory_calls(SessionKind::Race, laps, &back).contains(&"missed".to_string())
    };
    assert!(!missed(101.9));
    assert!(missed(102.0));
}

#[test]
fn a_mandatory_stop_not_made_is_told_closing_then_missed() {
    let mut st = state();
    let other = car(0, 1, 2, 0.5);
    let window = PitWindow {
        from: 2.0,
        to: 3.0,
        unit: WindowUnit::Lap,
    };
    // Lap 2 to lap 4 at 10 s a frame, never in the pits.
    for (i, (laps, pct)) in [(1, 0.5), (2, 0.1), (2, 0.6), (3, 0.1), (3, 0.2)]
        .into_iter()
        .enumerate()
    {
        let mut f = frame(
            SessionKind::Race,
            10.0 * i as f64,
            vec![other.clone(), car(1, 2, laps, pct)],
            1,
        );
        let pit = &mut f.player.as_mut().unwrap().car.pit;
        pit.window = Some(window);
        pit.mandatory_done = Some(false);
        st.ingest(f);
        if laps == 2 {
            // On the last lap of the window: the plans must stop on it.
            let r = st.strategy().unwrap();
            assert_eq!(
                r.mandatory,
                Some(Mandatory {
                    from_lap: 3,
                    to_lap: 3,
                    estimated: false
                })
            );
        }
    }
    let told = events_of(&st, &["mandatory_stop"]);
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(told[0]["kind"], "closing");
    assert_eq!(told[0]["laps_left"], 1);
    assert_eq!(told[0]["session_time_s"], 10.0);
    assert_eq!(told[1]["kind"], "missed");
    assert_eq!(told[1]["session_time_s"], 40.0);
}

/// The fuel told at half distance of a 20 lap race, 2 L a lap, with this
/// much in the tank at the line of lap 10.
fn fuel_at_half(fuel_at_10: f64) -> Vec<serde_json::Value> {
    let mut st = state();
    for (i, done) in [8, 9, 10].into_iter().enumerate() {
        let mut me = car(0, 1, done, 0.0);
        me.last_lap_s = Some(100.0 + i as f64);
        let mut f = frame(SessionKind::Race, 100.0 * (i + 1) as f64, vec![me], 0);
        f.session.laps_total = Some(20);
        f.session.laps_remaining = Some(20 - done);
        let p = f.player.as_mut().unwrap();
        p.fuel_l = Some(fuel_at_10 + 2.0 * (10 - done) as f64);
        p.fuel_capacity_l = Some(100.0);
        st.ingest(f);
        if done == 9 {
            assert!(events_of(&st, &["fuel_check"]).is_empty(), "not half yet");
        }
    }
    events_of(&st, &["fuel_check"])
}

/// Whether the fuel is told when the line of lap 10 of a race (21 L in the
/// tank, 2 L a lap) has these time and laps left of these totals.
fn half_told(time: Option<(f64, f64)>, laps: Option<(i32, i32)>) -> bool {
    let mut st = state();
    for (i, done) in [8, 9, 10].into_iter().enumerate() {
        let mut me = car(0, 1, done, 0.0);
        me.last_lap_s = Some(100.0 + i as f64);
        let mut f = frame(SessionKind::Race, 100.0 * (i + 1) as f64, vec![me], 0);
        let s = &mut f.session;
        if done == 10 {
            (s.time_remaining_s, s.time_total_s) = (time.map(|t| t.0), time.map(|t| t.1));
            (s.laps_remaining, s.laps_total) = (laps.map(|l| l.0), laps.map(|l| l.1));
        } else {
            (s.laps_remaining, s.laps_total) = (Some(20 - done), Some(20));
        }
        let p = f.player.as_mut().unwrap();
        p.fuel_l = Some(21.0 + 2.0 * (10 - done) as f64);
        p.fuel_capacity_l = Some(100.0);
        st.ingest(f);
    }
    !events_of(&st, &["fuel_check"]).is_empty()
}

#[test]
fn half_distance_is_half_the_time_or_half_the_laps() {
    // Half the time left, whatever the laps.
    assert!(half_told(Some((1800.0, 3600.0)), Some((15, 20))));
    assert!(!half_told(Some((1801.0, 3600.0)), Some((15, 20))));
    // No time left or no total known: the laps decide.
    assert!(!half_told(Some((0.0, 3600.0)), Some((15, 20))));
    assert!(half_told(Some((1800.0, 0.0)), Some((10, 20))));
    assert!(half_told(None, Some((10, 20))));
    assert!(!half_told(None, Some((0, 20))));
    assert!(!half_told(None, None));
}

#[test]
fn the_fuel_is_told_at_half_distance() {
    let one = |fuel: f64| {
        let told = fuel_at_half(fuel);
        assert_eq!(told.len(), 1, "{told:?}");
        told.into_iter().next().unwrap()
    };
    // Ten laps to go at 2 L: 20 L to the flag.
    let ok = one(21.0);
    assert_eq!(ok["state"], "ok");
    assert_eq!(ok["to_finish_l"], -1.0);
    assert_eq!(ok["stops"], 0);
    assert_eq!(ok["per_lap_l"], 2.0);
    assert!(ok.get("target_per_lap_l").is_none());
    assert_eq!(one(20.99)["state"], "tight");
    assert_eq!(one(20.0)["state"], "tight");
    let save = one(18.0);
    assert_eq!(save["state"], "save");
    assert_eq!(save["stops"], 1);
    assert!((save["target_per_lap_l"].as_f64().unwrap() - 1.8).abs() < 1e-9);
    assert_eq!(
        save["text"],
        "fuel at half distance: 1.80L/lap (10% less) for one stop fewer"
    );
    let stop = one(17.9);
    assert_eq!(stop["state"], "stop");
    assert!(stop.get("target_per_lap_l").is_none());
    assert_eq!(stop["text"], "fuel at half distance: 1 stop(s) needed");
}

#[test]
fn a_penalty_to_serve_is_told_given_and_served() {
    let mut st = state();
    let pen = Penalty {
        kind: PenaltyKind::DriveThrough,
        count: 1,
        seconds: None,
        laps_left: None,
    };
    for (t, penalty, in_lane) in [
        (1.0, None, false),
        (2.0, Some(pen), false),
        (3.0, Some(pen), true),
        (4.0, None, true),
    ] {
        let mut me = car(0, 1, 3, 0.5);
        me.on_pit_road = in_lane;
        let mut f = frame(SessionKind::Race, t, vec![me], 0);
        f.player.as_mut().unwrap().car.pit.penalty = penalty;
        st.ingest(f);
    }
    let told = events_of(&st, &["penalty_to_serve"]);
    let states: Vec<(&str, f64)> = told
        .iter()
        .map(|e| {
            (
                e["state"].as_str().unwrap(),
                e["session_time_s"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(states, [("new", 2.0), ("served", 4.0)]);
    assert_eq!(told[0]["kind"], "drive_through");
    assert_eq!(told[0]["text"], "penalty to serve: drive through");
}

#[test]
fn the_place_behind_the_pace_car_is_told_under_caution() {
    let mut st = state();
    let mut cars = vec![car(0, 1, 5, 0.5), car(1, 2, 5, 0.49), car(2, 3, 5, 0.48)];
    for (c, (line, row)) in cars.iter_mut().zip([(1, 1), (2, 1), (1, 2)]) {
        (c.extra.pace_line, c.extra.pace_row) = (Some(line), Some(row));
    }
    for t in [10.0, 11.0, 12.0, 13.0] {
        let mut f = frame(SessionKind::Race, t, cars.clone(), 2);
        f.session.flags = vec![Flag::Caution];
        st.ingest(f);
    }
    let told = events_of(&st, &["pace_order"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["session_time_s"], 12.0);
    assert_eq!(
        (&told[0]["line"], &told[0]["row"], &told[0]["lines"]),
        (&1.into(), &2.into(), &2.into())
    );
    assert_eq!(told[0]["number"], "10");
    assert_eq!(
        told[0]["text"],
        "pace order: line 1 of 2, row 2, follow #10 Driver 0"
    );
    // The car to follow is the one a row ahead in the player's own line,
    // not the first car a row ahead.
    let mut st = state();
    let mut cars = vec![car(0, 2, 5, 0.5), car(1, 1, 5, 0.49), car(2, 3, 5, 0.48)];
    for (c, (line, row)) in cars.iter_mut().zip([(2, 1), (1, 1), (1, 2)]) {
        (c.extra.pace_line, c.extra.pace_row) = (Some(line), Some(row));
    }
    for t in [10.0, 11.0, 12.0, 13.0] {
        let mut f = frame(SessionKind::Race, t, cars.clone(), 2);
        f.session.flags = vec![Flag::Caution];
        st.ingest(f);
    }
    assert_eq!(events_of(&st, &["pace_order"])[0]["number"], "11");
}

#[test]
fn the_leader_pitting_is_told_however_far_ahead() {
    let field: Vec<CarState> = (0..8).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    // The player P6: the leader is told, P2 is not.
    assert!(pit_reported(field.clone(), 5, 0));
    assert!(!pit_reported(field.clone(), 5, 1));
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, field.clone(), 5));
    let mut cars = field;
    cars[0].on_pit_road = true;
    st.ingest(frame(SessionKind::Race, 2.0, cars, 5));
    let told = events_of(&st, &["pit_entry"]);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0]["is_leader"], true);
    assert_eq!(told[0]["text"], "pit in: the leader #10 Driver 0");
}

#[test]
fn cars_near_or_leading_on_other_tyres_are_told() {
    let mut field: Vec<CarState> = (0..8).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    for c in &mut field {
        c.extra.tyre_compound = Some("soft".into());
    }
    let mut st = state();
    st.ingest(frame(SessionKind::Race, 1.0, field.clone(), 5));
    // The leader, a car next to the player, one far off and the player.
    for i in [0, 4, 1, 5] {
        field[i].extra.tyre_compound = Some("hard".into());
    }
    st.ingest(frame(SessionKind::Race, 2.0, field.clone(), 5));
    // The game not telling for a frame is no change.
    field[4].extra.tyre_compound = None;
    st.ingest(frame(SessionKind::Race, 3.0, field.clone(), 5));
    field[4].extra.tyre_compound = Some("hard".into());
    st.ingest(frame(SessionKind::Race, 4.0, field, 5));
    let told = events_of(&st, &["tyre_change"]);
    let who: Vec<(&str, bool)> = told
        .iter()
        .map(|e| (e["number"].as_str().unwrap(), e["is_leader"] == true))
        .collect();
    assert_eq!(who, [("10", true), ("14", false)]);
    assert_eq!(told[0]["from"], "soft");
    assert_eq!(told[0]["to"], "hard");
    assert_eq!(told[0]["text"], "tyres #10 Driver 0: soft -> hard");
}

#[test]
fn a_new_leader_is_told_once_it_has_led_for_a_while() {
    let field: Vec<CarState> = (0..4).map(|i| car(i, i as u32 + 1, 3, 0.5)).collect();
    let mut st = state();
    let swapped = |a: usize, b: usize| {
        let mut cars = field.clone();
        let (pa, pb) = (cars[a].position, cars[b].position);
        (cars[a].position, cars[a].class_position) = (pb, pb);
        (cars[b].position, cars[b].class_position) = (pa, pa);
        cars
    };
    // The first leader is no news, however long.
    for t in [0.0, LEADER_HOLD_S, 20.0] {
        st.ingest(frame(SessionKind::Race, t, field.clone(), 3));
    }
    // P2 leads for less than the hold, then for good.
    st.ingest(frame(SessionKind::Race, 30.0, swapped(0, 1), 3));
    st.ingest(frame(
        SessionKind::Race,
        30.0 + LEADER_HOLD_S - 0.01,
        swapped(0, 1),
        3,
    ));
    st.ingest(frame(SessionKind::Race, 36.0, field.clone(), 3));
    assert!(events_of(&st, &["leader_changed"]).is_empty());
    st.ingest(frame(SessionKind::Race, 40.0, swapped(0, 1), 3));
    st.ingest(frame(
        SessionKind::Race,
        40.0 + LEADER_HOLD_S,
        swapped(0, 1),
        3,
    ));
    st.ingest(frame(SessionKind::Race, 50.0, swapped(0, 1), 3));
    let told = events_of(&st, &["leader_changed"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["session_time_s"], 45.0);
    assert_eq!(told[0]["number"], "11");
    assert_eq!(told[0]["is_player"], false);
    assert!(told[0].get("class_name").is_none(), "one class");
    // The player in the lead.
    st.ingest(frame(SessionKind::Race, 60.0, swapped(0, 3), 3));
    st.ingest(frame(SessionKind::Race, 70.0, swapped(0, 3), 3));
    let told = events_of(&st, &["leader_changed"]);
    assert_eq!(told.len(), 2);
    assert_eq!(told[1]["is_player"], true);
    // Outside a race, or a race not under way: no leader to tell.
    for (kind, phase) in [
        (SessionKind::Practice, SessionPhase::Racing),
        (SessionKind::Race, SessionPhase::Checkered),
    ] {
        let mut st = state();
        for (t, cars) in [(0.0, field.clone()), (10.0, field.clone())]
            .into_iter()
            .chain([20.0, 30.0, 40.0].map(|t| (t, swapped(0, 1))))
        {
            let mut f = frame(kind, t, cars, 3);
            f.session.phase = phase;
            st.ingest(f);
        }
        assert!(events_of(&st, &["leader_changed"]).is_empty(), "{kind:?}");
    }
}

#[test]
fn a_slower_class_ahead_fighting_beyond_the_call_is_battling() {
    let mut me = car(0, 1, 5, 0.50);
    me.best_lap_s = Some(99.0);
    let gt4 = |idx: usize, pct: f64| {
        let mut c = car(idx, idx as u32 + 1, 5, pct);
        (c.class_name, c.class_id, c.best_lap_s) = (Some("GT4".into()), Some(2), Some(105.0));
        c
    };
    // 100 s laps: 2.9 s and 3.8 s ahead.
    let mut st = state();
    st.ingest(frame(
        SessionKind::Race,
        10.0,
        vec![me.clone(), gt4(1, 0.529), gt4(2, 0.538)],
        0,
    ));
    let told = events_of(&st, &["traffic"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["kind"], "slower_class");
    assert_eq!(told[0]["number"], "11");
    assert_eq!(told[0]["battling"], true);
    assert!((told[0]["gap_s"].as_f64().unwrap() - 2.9).abs() < 1e-9);
}

#[test]
fn the_pit_limiter_is_reminded_on_the_way_in() {
    let mut st = state();
    // Another car drives into pit road at 90 % of the lap.
    let mut other = car(1, 2, 3, 0.895);
    let me = |pct: f64| car(0, 1, 4, pct);
    st.ingest(frame(
        SessionKind::Race,
        1.0,
        vec![me(0.5), other.clone()],
        0,
    ));
    other.lap_dist_pct = Some(0.90);
    other.on_pit_road = true;
    st.ingest(frame(
        SessionKind::Race,
        2.0,
        vec![me(0.51), other.clone()],
        0,
    ));
    assert_eq!(st.live().unwrap().values["pit_entry"], 90.0);
    let ingest = |st: &mut RaceState, t: f64, pct: f64, planned: bool, limiter: bool| {
        let mut f = frame(SessionKind::Race, t, vec![me(pct), other.clone()], 0);
        let car = &mut f.player.as_mut().unwrap().car;
        car.pit.planned = planned.then(|| "player requested".to_string());
        if limiter {
            car.warnings.push(Warning::PitLimiter);
        }
        st.ingest(f);
    };
    // Not going in: nothing, however near.
    ingest(&mut st, 3.0, 0.88, false, false);
    // Going in: told within 6 % of the lap, once.
    ingest(&mut st, 4.0, 0.8399, true, false);
    assert!(events_of(&st, &["pit_limiter_off"]).is_empty());
    ingest(&mut st, 5.0, 0.84, true, false);
    ingest(&mut st, 6.0, 0.86, true, false);
    let told = events_of(&st, &["pit_limiter_off"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["session_time_s"], 5.0);
    assert!((told[0]["to_pit_pct"].as_f64().unwrap() - 6.0).abs() < 1e-9);
    // With the limiter on: nothing.
    let mut st2 = st.clone();
    let mut f = frame(
        SessionKind::Race,
        7.0,
        vec![car(0, 1, 5, 0.87), other.clone()],
        0,
    );
    f.player.as_mut().unwrap().car.pit.planned = Some("player requested".into());
    f.player
        .as_mut()
        .unwrap()
        .car
        .warnings
        .push(Warning::PitLimiter);
    st2.ingest(f);
    assert_eq!(events_of(&st2, &["pit_limiter_off"]).len(), 1);
    // Off the track, or already on pit road: nothing either.
    for (off, pit) in [(true, false), (false, true)] {
        let mut st3 = st.clone();
        let mut me = car(0, 1, 5, 0.87);
        me.on_pit_road = pit;
        let mut f = frame(SessionKind::Race, 7.0, vec![me, other.clone()], 0);
        let p = f.player.as_mut().unwrap();
        p.car.pit.planned = Some("player requested".into());
        p.on_track = !off;
        st3.ingest(f);
        assert_eq!(
            events_of(&st3, &["pit_limiter_off"]).len(),
            1,
            "{off} {pit}"
        );
    }
    // The next lap, without it: again.
    let mut f = frame(
        SessionKind::Race,
        7.0,
        vec![car(0, 1, 5, 0.87), other.clone()],
        0,
    );
    f.player.as_mut().unwrap().car.pit.planned = Some("player requested".into());
    st.ingest(f);
    assert_eq!(events_of(&st, &["pit_limiter_off"]).len(), 2);
    // A penalty served in the pit lane takes the car in; one given back on
    // track or added to the time does not.
    for (kind, told) in [
        (PenaltyKind::DriveThrough, 3),
        (PenaltyKind::StopGo, 3),
        (PenaltyKind::Time, 2),
        (PenaltyKind::SlowDown, 2),
    ] {
        let mut st = st.clone();
        let mut f = frame(
            SessionKind::Race,
            8.0,
            vec![car(0, 1, 6, 0.87), other.clone()],
            0,
        );
        f.player.as_mut().unwrap().car.pit.penalty = Some(Penalty {
            kind,
            count: 1,
            seconds: None,
            laps_left: None,
        });
        st.ingest(f);
        let n = events_of(&st, &["pit_limiter_off"]).len();
        assert_eq!(n, told, "{kind:?}");
    }
    // On another track the entry learnt here says nothing.
    let mut st = st.clone();
    let mut f = frame(
        SessionKind::Race,
        8.0,
        vec![car(0, 1, 6, 0.87), other.clone()],
        0,
    );
    f.session.track.as_mut().unwrap().name = "Elsewhere".into();
    f.player.as_mut().unwrap().car.pit.planned = Some("player requested".into());
    st.ingest(f);
    assert_eq!(events_of(&st, &["pit_limiter_off"]).len(), 2);
    assert_eq!(st.live().unwrap().values.get("pit_entry"), None);
}

#[test]
fn the_end_of_the_service_in_the_box_is_told() {
    let mut st = state();
    let mut me = car(0, 1, 4, 0.1);
    me.on_pit_road = true;
    for (t, active) in [
        (1.0, Some(false)),
        (2.0, Some(true)),
        (9.5, Some(true)),
        (10.0, Some(false)),
    ] {
        let mut f = frame(SessionKind::Race, t, vec![me.clone()], 0);
        let pit = &mut f.player.as_mut().unwrap().car.pit;
        (pit.service_active, pit.in_stall) = (active, Some(true));
        st.ingest(f);
    }
    let told = events_of(&st, &["pit_stop_done"]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["service_s"], 8.0);
    assert_eq!(told[0]["text"], "pit stop done: 8.0s of service, go");
}

#[test]
fn the_end_of_the_service_is_told_when_the_stall_ends_with_it() {
    // AMS2 tells the service and the stall from one value: both end at once.
    let run = |serviced_on_pit_road: bool, last_on_pit_road: bool| {
        let mut st = state();
        for (t, active) in [(2.0, true), (9.5, true), (10.0, false)] {
            let mut me = car(0, 1, 4, 0.1);
            me.on_pit_road = if active {
                serviced_on_pit_road
            } else {
                last_on_pit_road
            };
            let mut f = frame(SessionKind::Race, t, vec![me], 0);
            let pit = &mut f.player.as_mut().unwrap().car.pit;
            (pit.service_active, pit.in_stall) = (Some(active), Some(active));
            st.ingest(f);
        }
        events_of(&st, &["pit_stop_done"])
    };
    let told = run(true, true);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["service_s"], 8.0);
    // Already out of the pit lane: no call to go.
    assert!(run(true, false).is_empty());
    // Never in the pit lane while it ran: not a stop in the box.
    assert!(run(false, true).is_empty());
}

#[test]
fn a_car_in_trouble_ahead_is_told_with_the_corner() {
    // Suzuka, 5780 m, a 100 s lap: 57.8 m/s on average, crawling under 17.34.
    let at = |t: f64, other_pct: f64, kmh: f64, surface: TrackSurface| {
        let me = car(0, 2, 3, 0.6);
        let mut other = car(1, 1, 3, other_pct);
        other.extra.speed_mps = Some(kmh / 3.6);
        other.surface = surface;
        let mut f = frame(SessionKind::Race, t, vec![me, other], 0);
        let track = f.session.track.as_mut().unwrap();
        track.name = "Suzuka".into();
        track.length_m = Some(5780.0);
        f.player.as_mut().unwrap().speed_mps = Some(150.0 / 3.6);
        f
    };
    let told = |st: &RaceState| events_of(st, &["incident_ahead"]);
    // Off the track at 100 km/h in Spoon, 289 m ahead, for a second.
    let mut st = state();
    st.ingest(at(1.0, 0.65, 100.0, TrackSurface::OffTrack));
    st.ingest(at(1.9, 0.65, 100.0, TrackSurface::OffTrack));
    assert!(told(&st).is_empty(), "not for a second yet");
    st.ingest(at(2.0, 0.65, 100.0, TrackSurface::OffTrack));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["kind"], "off_track");
    assert_eq!(e[0]["car_idx"], 1);
    assert_eq!(e[0]["number"], "11");
    assert_eq!(e[0]["ahead_m"], 289.0);
    assert_eq!(e[0]["corner"], "スプーン");
    let text = &st.event_log().last(1)[0].text;
    assert_eq!(text, "car off track 289 m ahead at スプーン: #11 Driver 1");
    // Still off: once.
    st.ingest(at(5.0, 0.65, 100.0, TrackSurface::OffTrack));
    assert_eq!(told(&st).len(), 1);
    // Back on, then crawling at 62 km/h (17.2 m/s): slow, told again.
    st.ingest(at(6.0, 0.65, 100.0, TrackSurface::OnTrack));
    st.ingest(at(7.0, 0.65, 62.0, TrackSurface::OnTrack));
    st.ingest(at(8.0, 0.65, 62.0, TrackSurface::OnTrack));
    let e = told(&st);
    assert_eq!(e.len(), 2);
    assert_eq!(e[1]["kind"], "slow");
    // 63 km/h (17.5 m/s) is not crawling.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        st.ingest(at(t, 0.65, 63.0, TrackSurface::OnTrack));
    }
    assert!(told(&st).is_empty());
    // Nor is exactly the crawling speed.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        let mut f = at(t, 0.65, 0.0, TrackSurface::OnTrack);
        f.cars[1].extra.speed_mps = Some(CRAWLING * (5780.0 / 100.0));
        st.ingest(f);
    }
    assert!(told(&st).is_empty());
    // On pit road nothing is trouble.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        let mut f = at(t, 0.65, 100.0, TrackSurface::OffTrack);
        f.cars[1].on_pit_road = true;
        st.ingest(f);
    }
    assert!(told(&st).is_empty());
    // Off, then slow: the second starts its own second.
    let mut st = state();
    st.ingest(at(1.0, 0.65, 100.0, TrackSurface::OffTrack));
    st.ingest(at(1.5, 0.65, 50.0, TrackSurface::OnTrack));
    st.ingest(at(2.0, 0.65, 50.0, TrackSurface::OnTrack));
    assert!(told(&st).is_empty());
    st.ingest(at(2.5, 0.65, 50.0, TrackSurface::OnTrack));
    assert_eq!(told(&st)[0]["kind"], "slow");
    // A standing car is the stopped call, not this one.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        st.ingest(at(t, 0.65, 10.0, TrackSurface::OffTrack));
    }
    assert!(told(&st).is_empty());
    // Over 600 m ahead (0.71: 636 m), or behind: not told.
    let mut st = state();
    for t in [1.0, 2.0] {
        st.ingest(at(t, 0.71, 100.0, TrackSurface::OffTrack));
        st.ingest(at(t + 0.5, 0.55, 100.0, TrackSurface::OffTrack));
    }
    assert!(told(&st).is_empty());
    // Between named places: the nearest one.
    let mut st = state();
    for t in [1.0, 2.0] {
        st.ingest(at(t, 0.61, 100.0, TrackSurface::OffTrack));
    }
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["ahead_m"], 57.8);
    assert_eq!(e[0]["corner"], "スプーン付近");
}

#[test]
fn damage_to_a_part_is_told_once_a_level_after_it_settles() {
    let at = |t: f64, front: f64, rf: f64| {
        let mut f = frame(SessionKind::Race, t, vec![car(0, 1, 3, 0.5)], 0);
        f.player.as_mut().unwrap().car.damage = Some(Damage {
            front: Some(front),
            suspension: [Some(0.0), Some(rf), Some(0.0), Some(0.0)],
            ..Default::default()
        });
        f
    };
    let told = |st: &RaceState| events_of(st, &["part_damage"]);
    // Worse and still growing: the second starts again with each change.
    let mut st = state();
    for (t, front) in [(1.0, 0.0), (2.0, 0.4), (2.6, 0.5), (3.0, 0.5), (3.59, 0.5)] {
        st.ingest(at(t, front, 0.0));
    }
    assert!(told(&st).is_empty(), "{:?}", told(&st));
    st.ingest(at(3.6, 0.5, 0.0));
    assert_eq!(told(&st)[0]["pct"], 50.0);
    let mut st = state();
    // What is there when reading starts is no news.
    st.ingest(at(1.0, 0.2, 0.0));
    // A crash over two frames: told once, a second after it stopped growing.
    st.ingest(at(2.0, 0.3, 0.1));
    st.ingest(at(2.5, 0.4, 0.15));
    st.ingest(at(3.4, 0.4, 0.15));
    assert!(told(&st).is_empty(), "still settling");
    st.ingest(at(3.5, 0.4, 0.15));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["part"], "front");
    assert_eq!(e[0]["level"], "major");
    assert_eq!(e[0]["pct"], 40.0);
    assert_eq!(e[0]["also"], serde_json::json!(["RF suspension"]));
    let text = &st.event_log().last(1)[0].text;
    assert_eq!(text, "damage: front major 40% (also RF suspension)");
    // The same levels again: nothing; just under the next: nothing.
    st.ingest(at(5.0, 0.89, 0.39));
    st.ingest(at(7.0, 0.89, 0.39));
    assert_eq!(told(&st).len(), 1);
    // Destroyed at 90 %.
    st.ingest(at(8.0, 0.9, 0.39));
    st.ingest(at(9.0, 0.9, 0.39));
    let e = told(&st);
    assert_eq!(e.len(), 2);
    assert_eq!(
        (&e[1]["part"], &e[1]["level"]),
        (&"front".into(), &"destroyed".into())
    );
    assert!(e[1].get("also").is_none());
    // Repaired, then hurt again: told again.
    st.ingest(at(10.0, 0.0, 0.0));
    st.ingest(at(11.0, 0.14, 0.0));
    st.ingest(at(13.0, 0.14, 0.0));
    assert_eq!(told(&st).len(), 2, "under 15 % is not minor");
    st.ingest(at(14.0, 0.15, 0.0));
    st.ingest(at(15.0, 0.15, 0.0));
    let e = told(&st);
    assert_eq!(e.len(), 3);
    assert_eq!(
        (&e[2]["part"], &e[2]["level"]),
        (&"front".into(), &"minor".into())
    );
}

#[test]
fn a_stalled_engine_on_the_track_is_told_once_a_stall() {
    let at = |t: f64, stalled: bool, pit: bool| {
        let mut me = car(0, 1, 3, 0.5);
        me.on_pit_road = pit;
        let mut f = frame(SessionKind::Race, t, vec![me], 0);
        if stalled {
            f.player.as_mut().unwrap().car.warnings = vec![Warning::Stalled];
        }
        f
    };
    let told = |st: &RaceState| events_of(st, &["engine_stalled"]).len();
    let mut st = state();
    st.ingest(at(1.0, true, false));
    st.ingest(at(1.9, true, false));
    assert_eq!(told(&st), 0, "not for a second yet");
    st.ingest(at(2.0, true, false));
    assert_eq!(told(&st), 1);
    assert_eq!(st.event_log().last(1)[0].text, "engine stalled");
    st.ingest(at(5.0, true, false));
    assert_eq!(told(&st), 1);
    // Started again, stalled again: told again.
    st.ingest(at(6.0, false, false));
    st.ingest(at(7.0, true, false));
    st.ingest(at(8.0, true, false));
    assert_eq!(told(&st), 2);
    // In the pit lane the engine is off on purpose.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        st.ingest(at(t, true, true));
    }
    assert_eq!(told(&st), 0);
}

#[test]
fn a_locked_wheel_is_told_once_a_lap_with_the_corner() {
    // 40 m/s: locked under 30 m/s (25 % slower).
    let at_wheel = |t: f64, lap: i32, locked: usize, v: f64, brake: f64| {
        let mut f = frame(SessionKind::Race, t, vec![car(0, 1, lap, 0.5)], 0);
        let track = f.session.track.as_mut().unwrap();
        track.name = "Suzuka".into();
        track.length_m = Some(5780.0);
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(40.0);
        p.brake = Some(brake);
        let mut w = Wheels::default();
        for (i, wheel) in [&mut w.lf, &mut w.rf, &mut w.lr, &mut w.rr]
            .into_iter()
            .enumerate()
        {
            wheel.speed_mps = Some(if i == locked { v } else { 40.0 });
        }
        p.car.wheels = Some(w);
        f
    };
    let at = |t: f64, lap: i32, lf: f64, brake: f64| at_wheel(t, lap, 0, lf, brake);
    let told = |st: &RaceState| events_of(st, &["lock_up"]);
    let mut st = state();
    st.ingest(at(1.0, 3, 29.9, 0.8));
    st.ingest(at(1.29, 3, 29.9, 0.8));
    assert!(told(&st).is_empty(), "not for 0.3 s yet");
    st.ingest(at(1.3, 3, 29.9, 0.8));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["wheel"], "lf");
    assert_eq!(e[0]["axle"], "front");
    assert_eq!(e[0]["corner"], "ヘアピン");
    assert_eq!(st.event_log().last(1)[0].text, "lock-up LF at ヘアピン");
    // Again on the same lap: not told; on the next: told.
    st.ingest(at(2.0, 3, 40.0, 0.8));
    st.ingest(at(3.0, 3, 20.0, 0.8));
    st.ingest(at(4.0, 3, 20.0, 0.8));
    assert_eq!(told(&st).len(), 1);
    st.ingest(at(5.0, 4, 20.0, 0.8));
    st.ingest(at(6.0, 4, 20.0, 0.8));
    assert_eq!(told(&st).len(), 2);
    // At 30 m/s exactly, or off the brakes (0.2): not locked.
    let mut st = state();
    for t in [1.0, 2.0, 3.0] {
        st.ingest(at(t, 3, 30.0, 0.8));
        st.ingest(at(t + 0.5, 3, 20.0, 0.2));
    }
    assert!(told(&st).is_empty());
    // Locked for long, but off the brakes (0.2 exactly), too slow (under
    // 15 m/s), off the track or on pit road: not a lock-up.
    let held = |edit: &dyn Fn(&mut Frame)| {
        let mut st = state();
        for t in [1.0, 1.5, 2.0] {
            let mut f = at(t, 3, 5.0, 0.8);
            edit(&mut f);
            st.ingest(f);
        }
        told(&st).len()
    };
    assert_eq!(held(&|_| {}), 1);
    assert_eq!(held(&|f| f.player.as_mut().unwrap().brake = Some(0.2)), 0);
    assert_eq!(
        held(&|f| {
            let p = f.player.as_mut().unwrap();
            p.speed_mps = Some(14.9);
            p.car.wheels.as_mut().unwrap().lf.speed_mps = Some(1.0);
        }),
        0
    );
    assert_eq!(held(&|f| f.player.as_mut().unwrap().on_track = false), 0);
    assert_eq!(held(&|f| f.cars[0].on_pit_road = true), 0);
    assert_eq!(held(&|f| f.cars[0].surface = TrackSurface::OffTrack), 0);
    // Held at 30 m/s on the brakes: still not locked.
    let mut st = state();
    for t in [1.0, 1.5, 2.0] {
        st.ingest(at(t, 3, 30.0, 0.8));
    }
    assert!(told(&st).is_empty());
    // The left rear: the rear axle.
    let mut st = state();
    st.ingest(at_wheel(1.0, 3, 2, 20.0, 0.8));
    st.ingest(at_wheel(1.5, 3, 2, 20.0, 0.8));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["wheel"], "lr");
    assert_eq!(e[0]["axle"], "rear");
    assert_eq!(st.event_log().last(1)[0].text, "lock-up LR at ヘアピン");
}

#[test]
fn a_spinning_wheel_is_told_once_a_lap_with_the_corner() {
    // 20 m/s: spinning over 25 m/s (25 % faster).
    let at_wheel = |t: f64, lap: i32, spun: usize, v: f64, throttle: f64| {
        let mut f = frame(SessionKind::Race, t, vec![car(0, 1, lap, 0.5)], 0);
        let track = f.session.track.as_mut().unwrap();
        track.name = "Suzuka".into();
        track.length_m = Some(5780.0);
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(20.0);
        p.throttle = Some(throttle);
        p.brake = Some(0.0);
        let mut w = Wheels::default();
        for (i, wheel) in [&mut w.lf, &mut w.rf, &mut w.lr, &mut w.rr]
            .into_iter()
            .enumerate()
        {
            wheel.speed_mps = Some(if i == spun { v } else { 20.0 });
        }
        p.car.wheels = Some(w);
        f
    };
    let at = |t: f64, lap: i32, rr: f64, throttle: f64| at_wheel(t, lap, 3, rr, throttle);
    let told = |st: &RaceState| events_of(st, &["wheel_spin"]);
    let mut st = state();
    st.ingest(at(1.0, 3, 25.1, 0.9));
    st.ingest(at(1.29, 3, 25.1, 0.9));
    assert!(told(&st).is_empty(), "not for 0.3 s yet");
    st.ingest(at(1.3, 3, 25.1, 0.9));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["wheel"], "rr");
    assert_eq!(e[0]["axle"], "rear");
    assert_eq!(e[0]["corner"], "ヘアピン");
    assert_eq!(st.event_log().last(1)[0].text, "wheelspin RR at ヘアピン");
    // Again on the same lap: not told; on the next: told.
    st.ingest(at(2.0, 3, 20.0, 0.9));
    st.ingest(at(3.0, 3, 30.0, 0.9));
    st.ingest(at(4.0, 3, 30.0, 0.9));
    assert_eq!(told(&st).len(), 1);
    st.ingest(at(5.0, 4, 30.0, 0.9));
    st.ingest(at(6.0, 4, 30.0, 0.9));
    assert_eq!(told(&st).len(), 2);
    // Spinning for long, but at 25 m/s exactly, off the throttle (0.5
    // exactly), too slow (under 5 m/s), off the track or on pit road: not
    // wheelspin.
    let held = |edit: &dyn Fn(&mut Frame)| {
        let mut st = state();
        for t in [1.0, 1.5, 2.0] {
            let mut f = at(t, 3, 40.0, 0.9);
            edit(&mut f);
            st.ingest(f);
        }
        told(&st).len()
    };
    assert_eq!(held(&|_| {}), 1);
    assert_eq!(
        held(&|f| {
            let p = f.player.as_mut().unwrap();
            p.car.wheels.as_mut().unwrap().rr.speed_mps = Some(25.0);
        }),
        0
    );
    assert_eq!(
        held(&|f| f.player.as_mut().unwrap().throttle = Some(0.5)),
        0
    );
    assert_eq!(held(&|f| f.player.as_mut().unwrap().throttle = None), 0);
    assert_eq!(
        held(&|f| {
            let p = f.player.as_mut().unwrap();
            p.speed_mps = Some(4.9);
            p.car.wheels.as_mut().unwrap().rr.speed_mps = Some(40.0);
        }),
        0
    );
    assert_eq!(
        held(&|f| {
            let p = f.player.as_mut().unwrap();
            p.speed_mps = Some(5.0);
            p.car.wheels.as_mut().unwrap().rr.speed_mps = Some(40.0);
        }),
        1,
        "from 5 m/s"
    );
    assert_eq!(held(&|f| f.player.as_mut().unwrap().on_track = false), 0);
    assert_eq!(held(&|f| f.cars[0].on_pit_road = true), 0);
    assert_eq!(held(&|f| f.cars[0].surface = TrackSurface::OffTrack), 0);
    // The left front: the front axle, without a corner off the known track.
    let mut st = state();
    let off_map = |t: f64| {
        let mut f = at_wheel(t, 3, 0, 30.0, 0.9);
        f.session.track.as_mut().unwrap().name = "Nowhere".into();
        f
    };
    st.ingest(off_map(1.0));
    st.ingest(off_map(1.5));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["axle"], "front");
    assert_eq!(e[0].get("corner"), None);
    assert_eq!(st.event_log().last(1)[0].text, "wheelspin LF");
    // A lock-up and wheelspin are told apart.
    assert!(events_of(&st, &["lock_up"]).is_empty());
}

#[test]
fn a_tyre_losing_air_is_told_against_its_highest_on_the_set() {
    let at_speed = |t: f64, rr: f64, pit: bool, speed: f64| {
        let mut me = car(0, 1, 3, 0.5);
        me.on_pit_road = pit;
        let mut f = frame(SessionKind::Race, t, vec![me], 0);
        let p = f.player.as_mut().unwrap();
        p.speed_mps = Some(speed);
        let mut w = Wheels::default();
        for (i, wheel) in [&mut w.lf, &mut w.rf, &mut w.lr, &mut w.rr]
            .into_iter()
            .enumerate()
        {
            wheel.pressure_kpa = Some(if i == 3 { rr } else { 180.0 });
        }
        p.car.wheels = Some(w);
        f
    };
    let at = |t: f64, rr: f64, pit: bool| at_speed(t, rr, pit, 40.0);
    let told = |st: &RaceState| events_of(st, &["tyre_pressure_loss"]);
    let mut st = state();
    st.ingest(at(1.0, 170.0, false));
    st.ingest(at(2.0, 185.0, false));
    // 30 kPa under the highest is not yet losing; under it, for 3 s, is.
    st.ingest(at(3.0, 155.0, false));
    st.ingest(at(7.0, 155.0, false));
    assert!(told(&st).is_empty());
    st.ingest(at(8.0, 154.9, false));
    st.ingest(at(10.9, 154.9, false));
    assert!(told(&st).is_empty(), "not for 3 s yet");
    st.ingest(at(11.0, 150.0, false));
    let e = told(&st);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["corner"], "rr");
    assert_eq!(e[0]["kpa"], 150.0);
    assert_eq!(e[0]["from_kpa"], 185.0);
    assert_eq!(
        st.event_log().last(1)[0].text,
        "tyre losing air RR: 150 kPa, was 185"
    );
    st.ingest(at(20.0, 140.0, false));
    assert_eq!(told(&st).len(), 1, "once");
    // Back within 10 kPa of the highest, then losing again: told again.
    st.ingest(at(21.0, 175.0, false));
    st.ingest(at(22.0, 150.0, false));
    st.ingest(at(25.0, 150.0, false));
    assert_eq!(told(&st).len(), 2);
    // A stop starts the set again: 150 is then its highest.
    st.ingest(at(30.0, 150.0, true));
    st.ingest(at(40.0, 150.0, false));
    st.ingest(at(41.0, 125.0, false));
    st.ingest(at(45.0, 125.0, false));
    assert_eq!(told(&st).len(), 2, "25 under the new set's highest");
    st.ingest(at(46.0, 119.0, false));
    st.ingest(at(49.0, 119.0, false));
    assert_eq!(told(&st).len(), 3);
    // Not while slow (under 25 m/s), nor from a reading of zero.
    let mut st = state();
    st.ingest(at(1.0, 185.0, false));
    for t in [2.0, 6.0, 10.0] {
        st.ingest(at_speed(t, 150.0, false, 20.0));
    }
    for t in [11.0, 15.0, 19.0] {
        st.ingest(at(t, 0.0, false));
    }
    assert!(told(&st).is_empty());
}
