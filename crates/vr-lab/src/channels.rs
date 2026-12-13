//! What each channel of the player's car is: its name for a person, its
//! unit and the group it is shown in. Made from the columns the lake
//! writes, so a column added there shows up here.

use serde::Serialize;

/// One channel that can be drawn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelInfo {
    /// The column in the lake: `speed_kmh`, `lf_temp_m_c`.
    pub key: String,
    /// For a person: `速度`, `左前 タイヤ温度（中）`.
    pub label: String,
    pub unit: &'static str,
    pub group: Group,
}

/// Where a channel is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// Pedals, steering, gear.
    Driver,
    /// Speed, revs, accelerations.
    Motion,
    Brakes,
    Tyres,
    Suspension,
    Engine,
    Damage,
    Other,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Driver,
        Group::Motion,
        Group::Brakes,
        Group::Tyres,
        Group::Suspension,
        Group::Engine,
        Group::Damage,
        Group::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Driver => "操作",
            Group::Motion => "車の動き",
            Group::Brakes => "ブレーキ",
            Group::Tyres => "タイヤ",
            Group::Suspension => "サスペンション",
            Group::Engine => "エンジン・燃料",
            Group::Damage => "損傷",
            Group::Other => "その他",
        }
    }
}

/// The unit of a column, from the end of its name.
pub fn unit(key: &str) -> &'static str {
    const UNITS: [(&str, &str); 17] = [
        ("_kmh", "km/h"),
        ("_pct", "%"),
        ("_deg", "°"),
        ("_dps", "°/s"),
        ("_lph", "L/h"),
        ("_kpa", "kPa"),
        ("_bar", "bar"),
        ("_mps", "m/s"),
        ("_mm", "mm"),
        ("_km", "km"),
        ("_g", "G"),
        ("_s", "s"),
        ("_l", "L"),
        ("_c", "°C"),
        ("_m", "m"),
        ("_n", "N"),
        ("rpm", "rpm"),
    ];
    if key == "lap_time" {
        return "s";
    }
    if key == "voltage" {
        return "V";
    }
    UNITS
        .iter()
        .find(|(s, _)| key.ends_with(s))
        .map_or("", |(_, u)| u)
}

/// The name of a value of one wheel, and its group.
fn wheel(rest: &str) -> Option<(&'static str, Group)> {
    Some(match rest {
        "speed_kmh" => ("車輪速", Group::Motion),
        "brake_bar" => ("ブレーキ圧", Group::Brakes),
        "brake_temp_c" => ("ブレーキ温度", Group::Brakes),
        "ride_mm" => ("車高", Group::Suspension),
        "shock_mps" => ("ダンパー速度", Group::Suspension),
        "travel_mm" => ("ストローク", Group::Suspension),
        "load_n" => ("荷重", Group::Suspension),
        "camber_deg" => ("キャンバー", Group::Suspension),
        "temp_o_c" => ("タイヤ温度（外）", Group::Tyres),
        "temp_m_c" => ("タイヤ温度（中）", Group::Tyres),
        "temp_i_c" => ("タイヤ温度（内）", Group::Tyres),
        "core_c" => ("タイヤ内部温度", Group::Tyres),
        "hot_kpa" => ("空気圧（走行後）", Group::Tyres),
        "cold_kpa" => ("空気圧（冷間）", Group::Tyres),
        "pressure_kpa" => ("空気圧", Group::Tyres),
        "surface_m_c" => ("路面側温度", Group::Tyres),
        "tread_pct" => ("トレッド残り", Group::Tyres),
        "grip_pct" => ("グリップ", Group::Tyres),
        "tyre_km" => ("タイヤ走行距離", Group::Tyres),
        "damage_susp" => ("サスペンション損傷", Group::Damage),
        _ => return None,
    })
}

/// The name of a value of the car, and its group.
fn car(key: &str) -> Option<(&'static str, Group)> {
    Some(match key {
        "speed_kmh" => ("速度", Group::Motion),
        "throttle_pct" => ("アクセル", Group::Driver),
        "brake_pct" => ("ブレーキ", Group::Driver),
        "clutch_pct" => ("クラッチ", Group::Driver),
        "steer_deg" => ("ハンドル角", Group::Driver),
        "gear" => ("ギア", Group::Driver),
        "rpm" => ("回転数", Group::Motion),
        "lat_g" => ("横 G", Group::Motion),
        "long_g" => ("前後 G", Group::Motion),
        "yaw_dps" => ("ヨーレート", Group::Motion),
        "vel_x_mps" => ("前後速度", Group::Motion),
        "vel_y_mps" => ("横滑り速度", Group::Motion),
        "lap_time" => ("周の経過時間", Group::Other),
        "delta_best_s" => ("ベストとの差（ゲーム）", Group::Other),
        "delta_session_best_s" => ("セッションベストとの差（ゲーム）", Group::Other),
        "delta_optimal_s" => ("理論ベストとの差（ゲーム）", Group::Other),
        "fuel_l" => ("燃料", Group::Engine),
        "fuel_use_lph" => ("燃料消費", Group::Engine),
        "water_temp_c" => ("水温", Group::Engine),
        "oil_temp_c" => ("油温", Group::Engine),
        "oil_press_bar" => ("油圧", Group::Engine),
        "fuel_press_bar" => ("燃圧", Group::Engine),
        "oil_level_l" => ("オイル量", Group::Engine),
        "water_level_l" => ("冷却水量", Group::Engine),
        "voltage" => ("電圧", Group::Engine),
        "battery_pct" => ("バッテリー", Group::Engine),
        "ffb" => ("FFB", Group::Driver),
        "lap_m" => ("周の距離", Group::Other),
        "lap_pct" => ("周の割合", Group::Other),
        _ if key.starts_with("damage_") => ("損傷", Group::Damage),
        _ => return None,
    })
}

/// A value whose sign is a side (left or right), not more or less: its
/// size is what an average of it means.
pub fn sided(key: &str) -> bool {
    matches!(key, "steer_deg" | "lat_g" | "yaw_dps" | "vel_y_mps")
}

/// What a column is.
pub fn info(key: &str) -> ChannelInfo {
    let (label, group) = crate::lap::WHEELS
        .iter()
        .find_map(|(p, name)| {
            let rest = key.strip_prefix(p)?;
            let (what, group) = wheel(rest)?;
            Some((format!("{name} {what}"), group))
        })
        .or_else(|| {
            car(key).map(|(what, group)| {
                let label = match key.strip_prefix("damage_") {
                    Some(part) => format!("{what}（{part}）"),
                    None => what.to_string(),
                };
                (label, group)
            })
        })
        .unwrap_or_else(|| (key.to_string(), Group::Other));
    ChannelInfo {
        key: key.to_string(),
        label,
        unit: unit(key),
        group,
    }
}

/// The numeric channels of the player's car the lake keeps, in its order.
pub fn all() -> Vec<ChannelInfo> {
    vr_server::lake::telemetry_numbers()
        .into_iter()
        .filter(|k| !matches!(k.as_str(), "t" | "ts_ms" | "lap"))
        .map(|k| info(&k))
        .collect()
}

/// Channels drawn by default, top to bottom: what a driver looks at first.
pub const DEFAULT: [&str; 6] = [
    "speed_kmh",
    "throttle_pct",
    "brake_pct",
    "steer_deg",
    "gear",
    "lat_g",
];

#[cfg(test)]
mod tests {

    #[test]
    fn a_side_is_not_a_level() {
        assert!(sided("steer_deg") && sided("lat_g") && sided("yaw_dps") && sided("vel_y_mps"));
        assert!(!sided("long_g") && !sided("speed_kmh"));
    }

    use super::*;

    #[test]
    fn channels_have_names_units_and_groups() {
        let s = info("speed_kmh");
        assert_eq!(
            (s.label.as_str(), s.unit, s.group),
            ("速度", "km/h", Group::Motion)
        );
        let t = info("rf_temp_m_c");
        assert_eq!(
            (t.label.as_str(), t.unit, t.group),
            ("右前 タイヤ温度（中）", "°C", Group::Tyres)
        );
        let d = info("lr_shock_mps");
        assert_eq!(
            (d.label.as_str(), d.unit, d.group),
            ("左後 ダンパー速度", "m/s", Group::Suspension)
        );
        assert_eq!(info("damage_aero").label, "損傷（aero）");
        // Kept by the game in "other", yet named.
        for (key, label) in [
            ("lap_time", "周の経過時間"),
            ("delta_best_s", "ベストとの差（ゲーム）"),
            ("delta_session_best_s", "セッションベストとの差（ゲーム）"),
            ("delta_optimal_s", "理論ベストとの差（ゲーム）"),
            ("lap_m", "周の距離"),
            ("lap_pct", "周の割合"),
        ] {
            assert_eq!(
                (info(key).label.as_str(), info(key).group),
                (label, Group::Other)
            );
        }
        assert_eq!(
            Group::ALL.map(Group::label),
            [
                "操作",
                "車の動き",
                "ブレーキ",
                "タイヤ",
                "サスペンション",
                "エンジン・燃料",
                "損傷",
                "その他"
            ]
        );
        assert_eq!(info("gear").unit, "");
        assert_eq!(info("rpm").unit, "rpm");
        assert_eq!(info("lap_time").unit, "s");
        assert_eq!(info("voltage").unit, "V");
        let unknown = info("mystery");
        assert_eq!(
            (unknown.label.as_str(), unknown.group),
            ("mystery", Group::Other)
        );
    }

    #[test]
    fn every_numeric_column_of_the_lake_is_a_channel() {
        let all = all();
        assert!(all.len() > 100, "{}", all.len());
        assert_eq!(all[0].key, "lap_pct");
        for key in DEFAULT {
            assert!(all.iter().any(|c| c.key == key), "{key}");
        }
        assert!(
            !all.iter().any(|c| c.key == "warnings"),
            "text is not drawn"
        );
        let named = all.iter().filter(|c| c.group != Group::Other).count();
        assert!(
            named * 10 > all.len() * 9,
            "most have a group: {named}/{}",
            all.len()
        );
    }
}
