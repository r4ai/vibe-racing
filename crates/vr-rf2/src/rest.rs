//! Le Mans Ultimate's local REST API: what the shared memory does not hold,
//! the pit menu (what the next stop will do, virtual energy included).
//!
//! The game serves it on `localhost:6397` while it runs. It is asked at most
//! once a second, from [`crate::LmuSource`]'s `extras`, and left alone for a
//! while after it did not answer, so a game without it costs nothing.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vr_core::PitState;

pub const LMU_BASE: &str = "http://localhost:6397";
pub const PIT_MENU: &str = "/rest/garage/PitMenu/receivePitMenu";

/// No longer than this for an answer: the game is on this machine.
const TIMEOUT: Duration = Duration::from_millis(250);
/// Asked at most this often.
const EVERY: Duration = Duration::from_secs(1);
/// After no answer, left alone for this long.
const BACKOFF: Duration = Duration::from_secs(15);

/// Gets a path of the API: the body of a 200 answer.
pub trait Fetch: Send {
    fn get(&mut self, path: &str) -> Option<String>;
}

/// The API over HTTP.
pub struct Http {
    agent: ureq::Agent,
    base: String,
}

impl Http {
    pub fn new(base: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            base: base.trim_end_matches('/').to_string(),
        }
    }

    pub fn lmu() -> Self {
        Self::new(LMU_BASE)
    }
}

impl Fetch for Http {
    fn get(&mut self, path: &str) -> Option<String> {
        let mut r = self.agent.get(format!("{}{path}", self.base)).call().ok()?;
        if r.status() != 200 {
            return None;
        }
        r.body_mut().read_to_string().ok()
    }
}

/// One line of the pit menu.
#[derive(Debug, Clone, PartialEq)]
pub struct PitItem {
    /// Without the colon: `"FUEL"`, `"FL TIRE"`...
    pub name: String,
    /// The choice as the menu shows it, e.g. `"50L/5 laps"`.
    pub value: Option<String>,
    pub choices: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PitMenu {
    pub items: Vec<PitItem>,
}

/// The number a menu text starts with: `"50L/5 laps"` → 50,
/// `"141 (+1)"` → 141.
fn leading_number(s: &str) -> Option<f64> {
    let n: String = s
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    n.parse().ok()
}

/// `"New Medium "` → `"Medium"`; `"No Change"` → none.
fn new_compound(s: &str) -> Option<String> {
    let s = s.trim();
    let rest = s.strip_prefix("New ").or_else(|| s.strip_prefix("Used "))?;
    // `"Used Medium  -1%"`: the wear is not part of the name.
    let name = rest.split("  ").next().unwrap_or(rest).trim();
    (!name.is_empty()).then(|| name.to_string())
}

impl PitMenu {
    /// The answer of `receivePitMenu`.
    pub fn parse(body: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(body).ok()?;
        let items = v
            .as_array()?
            .iter()
            .filter_map(|it| {
                let name = it.get("name")?.as_str()?;
                let settings = it.get("settings").and_then(Value::as_array);
                let value = it
                    .get("currentSetting")
                    .and_then(Value::as_u64)
                    .and_then(|i| settings?.get(usize::try_from(i).ok()?))
                    .and_then(|s| s.get("text")?.as_str())
                    .map(str::to_string);
                Some(PitItem {
                    name: name.trim().trim_end_matches(':').trim().to_string(),
                    value,
                    choices: settings.map_or(0, Vec::len),
                })
            })
            .collect();
        Some(Self { items })
    }

    /// The first item called `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|i| i.name == name)
            .and_then(|i| i.value.as_deref())
    }

    /// Virtual energy to fill to, percent.
    pub fn virtual_energy_pct(&self) -> Option<f64> {
        self.get("VIRTUAL ENERGY").and_then(leading_number)
    }

    pub fn fuel_l(&self) -> Option<f64> {
        self.get("FUEL").and_then(leading_number)
    }

    /// What the next stop will do.
    pub fn apply(&self, pit: &mut PitState) {
        let mut requested = Vec::new();
        if self.virtual_energy_pct().is_some_and(|p| p > 0.0) {
            requested.push("virtual energy".to_string());
        }
        let fuel = self.fuel_l().filter(|f| *f > 0.0);
        if fuel.is_some() {
            requested.push("fuel".into());
        }
        let all = self.get("TIRES").and_then(new_compound);
        let mut compound = None;
        for (corner, tyre) in ["lf", "rf", "lr", "rr"]
            .into_iter()
            .zip(["FL TIRE", "FR TIRE", "RL TIRE", "RR TIRE"])
        {
            let this = match self.get(tyre) {
                Some(v) => new_compound(v),
                None => all.clone(),
            };
            if let Some(c) = this {
                requested.push(format!("{corner} tyre"));
                compound.get_or_insert(c);
            }
        }
        if self.get("REPLACE BRAKES") == Some("Yes") {
            requested.push("brakes".into());
        }
        let kpa = ["FL PRESS", "FR PRESS", "RL PRESS", "RR PRESS"]
            .map(|n| self.get(n).and_then(leading_number).filter(|p| *p > 0.0));
        pit.requested = requested;
        pit.requested_fuel_l = fuel;
        pit.requested_kpa = kpa;
        pit.requested_compound = compound;
    }

    /// For `Extras.info`.
    pub fn json(&self) -> Value {
        json!({
            "items": self.items.iter().map(|i| json!({
                "name": i.name,
                "value": i.value,
                "choices": i.choices,
            })).collect::<Vec<_>>(),
            "virtual_energy_pct": self.virtual_energy_pct(),
            "fuel_l": self.fuel_l(),
        })
    }
}

/// The API as one source sees it: what it last told and when to ask again.
pub struct Rest {
    fetch: Box<dyn Fetch>,
    next: Option<Instant>,
    menu: Option<PitMenu>,
}

impl Rest {
    pub fn new(fetch: Box<dyn Fetch>) -> Self {
        Self {
            fetch,
            next: None,
            menu: None,
        }
    }

    /// Ask again if it is time.
    pub fn refresh(&mut self, now: Instant) {
        if self.next.is_some_and(|n| now < n) {
            return;
        }
        match self.fetch.get(PIT_MENU).and_then(|b| PitMenu::parse(&b)) {
            Some(m) => {
                self.menu = Some(m);
                self.next = Some(now + EVERY);
            }
            None => {
                self.menu = None;
                self.next = Some(now + BACKOFF);
            }
        }
    }

    pub fn menu(&self) -> Option<&PitMenu> {
        self.menu.as_ref()
    }
}

#[cfg(test)]
pub mod testutil {
    use std::sync::{Arc, Mutex};

    use super::Fetch;

    /// Answers with what the test put in, and counts the questions.
    #[derive(Clone, Default)]
    pub struct Canned(pub Arc<Mutex<(Option<String>, usize)>>);

    impl Canned {
        pub fn answer(&self, body: Option<&str>) {
            self.0.lock().unwrap().0 = body.map(str::to_string);
        }

        pub fn asked(&self) -> usize {
            self.0.lock().unwrap().1
        }
    }

    impl Fetch for Canned {
        fn get(&mut self, path: &str) -> Option<String> {
            assert_eq!(path, super::PIT_MENU);
            let mut g = self.0.lock().unwrap();
            g.1 += 1;
            g.0.clone()
        }
    }

    pub const MENU: &str = r#"[
        {"PMC Value":1,"currentSetting":0,"default":0,"name":"DAMAGE:","settings":[{"text":"N/A"}]},
        {"PMC Value":4,"currentSetting":0,"default":0,"name":"DRIVER:","settings":[{"text":"Seven Smiles"}]},
        {"PMC Value":5,"currentSetting":2,"default":2,"name":"VIRTUAL ENERGY:","settings":[{"text":"0% 0 laps"},{"text":"1% 0 laps"},{"text":"85% 17 laps"}]},
        {"PMC Value":6,"currentSetting":1,"default":0,"name":"FUEL:","settings":[{"text":"5L/0 laps"},{"text":"50L/5 laps"}]},
        {"PMC Value":7,"currentSetting":0,"default":0,"name":"TIRES:","settings":[{"text":"No Change"},{"text":"New Medium "}]},
        {"PMC Value":12,"currentSetting":1,"default":0,"name":"FL TIRE:","settings":[{"text":"No Change"},{"text":"New Medium "}]},
        {"PMC Value":13,"currentSetting":0,"default":0,"name":"FR TIRE:","settings":[{"text":"No Change"},{"text":"New Medium "}]},
        {"PMC Value":14,"currentSetting":2,"default":0,"name":"RL TIRE:","settings":[{"text":"No Change"},{"text":"New Medium "},{"text":"Used Soft  -1%"}]},
        {"PMC Value":15,"currentSetting":0,"default":0,"name":"RR TIRE:","settings":[{"text":"No Change"}]},
        {"PMC Value":35,"currentSetting":1,"default":0,"name":"FL PRESS:","settings":[{"text":"140"},{"text":"141 (+1)"}]},
        {"PMC Value":36,"currentSetting":0,"default":0,"name":"FR PRESS:","settings":[{"text":"140"}]},
        {"PMC Value":43,"currentSetting":1,"default":0,"name":"REPLACE BRAKES:","settings":[{"text":"No"},{"text":"Yes"}]}
    ]"#;
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::testutil::{Canned, MENU};
    use super::*;

    #[test]
    fn reads_the_pit_menu() {
        let m = PitMenu::parse(MENU).unwrap();
        assert_eq!(m.items.len(), 12);
        assert_eq!(m.items[2].name, "VIRTUAL ENERGY");
        assert_eq!(m.items[2].choices, 3);
        assert_eq!(m.get("DRIVER"), Some("Seven Smiles"));
        assert_eq!(m.virtual_energy_pct(), Some(85.0));
        assert_eq!(m.fuel_l(), Some(50.0));
        let mut pit = PitState::default();
        m.apply(&mut pit);
        assert_eq!(
            pit.requested,
            ["virtual energy", "fuel", "lf tyre", "lr tyre", "brakes"]
        );
        assert_eq!(pit.requested_fuel_l, Some(50.0));
        assert_eq!(pit.requested_compound.as_deref(), Some("Medium"));
        assert_eq!(pit.requested_kpa, [Some(141.0), Some(140.0), None, None]);
        let j = m.json();
        assert_eq!(j["virtual_energy_pct"], 85.0);
        assert_eq!(j["items"][3]["value"], "50L/5 laps");
    }

    #[test]
    fn menu_edge_cases() {
        assert_eq!(PitMenu::parse("not json"), None);
        assert_eq!(PitMenu::parse("{}"), None);
        let m = PitMenu::parse(
            r#"[{"name":"TIRES:","currentSetting":1,"settings":[{"text":"No Change"},{"text":"New Wet "}]},
                {"name":"FUEL:","currentSetting":9,"settings":[]},
                {"currentSetting":0}]"#,
        )
        .unwrap();
        assert_eq!(m.items.len(), 2);
        assert_eq!(m.get("FUEL"), None, "the choice is out of range");
        let mut pit = PitState {
            requested_fuel_l: Some(9.0),
            ..Default::default()
        };
        m.apply(&mut pit);
        // Only TIRES: all four.
        assert_eq!(pit.requested, ["lf tyre", "rf tyre", "lr tyre", "rr tyre"]);
        assert_eq!(pit.requested_compound.as_deref(), Some("Wet"));
        assert_eq!(pit.requested_fuel_l, None);
        assert_eq!(leading_number(" 0.79"), Some(0.79));
        assert_eq!(leading_number("N/A"), None);
        assert_eq!(new_compound("No Change"), None);
        assert_eq!(new_compound("New "), None);
        assert_eq!(new_compound("Used Medium  -1%").as_deref(), Some("Medium"));
    }

    #[test]
    fn asks_once_a_second_and_backs_off() {
        let canned = Canned::default();
        let mut r = Rest::new(Box::new(canned.clone()));
        let t0 = Instant::now();
        r.refresh(t0);
        assert_eq!((canned.asked(), r.menu()), (1, None));
        // No answer: left alone for the back-off, not a moment less.
        canned.answer(Some(MENU));
        r.refresh(t0 + BACKOFF - Duration::from_millis(1));
        assert_eq!(canned.asked(), 1);
        r.refresh(t0 + BACKOFF);
        assert_eq!(canned.asked(), 2);
        assert_eq!(r.menu().unwrap().fuel_l(), Some(50.0));
        let t1 = t0 + BACKOFF;
        r.refresh(t1 + EVERY - Duration::from_millis(1));
        assert_eq!(canned.asked(), 2);
        canned.answer(Some("garbage"));
        r.refresh(t1 + EVERY);
        assert_eq!((canned.asked(), r.menu()), (3, None));
    }

    /// One HTTP answer from a local port.
    fn serve(status: &str, body: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let status = status.to_string();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(
                req.starts_with(&format!("GET {PIT_MENU} HTTP/1.1")),
                "{req}"
            );
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        format!("http://{addr}/")
    }

    #[test]
    fn http_asks_the_game() {
        let mut h = Http::new(&serve("200 OK", MENU));
        let body = h.get(PIT_MENU).unwrap();
        assert_eq!(PitMenu::parse(&body).unwrap().items.len(), 12);
        let mut h = Http::new(&serve("404 Not Found", "{}"));
        assert_eq!(h.get(PIT_MENU), None);
        // Nobody listening.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut h = Http::new(&format!("http://127.0.0.1:{port}"));
        assert_eq!(h.get(PIT_MENU), None);
        assert_eq!(Http::lmu().base, LMU_BASE);
    }

    #[test]
    fn nothing_at_zero() {
        let m = PitMenu::parse(
            r#"[{"name":"VIRTUAL ENERGY:","currentSetting":0,"settings":[{"text":"0% 0 laps"}]},
                {"name":"FUEL:","currentSetting":0,"settings":[{"text":"0L/0 laps"}]},
                {"name":"FL PRESS:","currentSetting":0,"settings":[{"text":"0"}]},
                {"name":"FR PRESS:","currentSetting":0,"settings":[{"text":"1"}]}]"#,
        )
        .unwrap();
        let mut pit = PitState::default();
        m.apply(&mut pit);
        assert!(pit.requested.is_empty(), "{:?}", pit.requested);
        assert_eq!(pit.requested_fuel_l, None);
        assert_eq!(pit.requested_kpa, [None, Some(1.0), None, None]);
    }
}
