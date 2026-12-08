//! A made-up session as the game would send it, for tests and fake games.

use crate::layout::{
    CAR_DAMAGE, CAR_SETUPS, CAR_STATUS, CAR_TELEMETRY, DAMAGE, EVENT, LAP, LAP_DATA, LAP_HISTORY,
    MOTION_EX, PARTICIPANT, PARTICIPANTS, SESSION, SESSION_HISTORY, SETUP, STATUS, TELEMETRY,
    Writer, id, packet,
};

/// One car of the field.
#[derive(Debug, Clone)]
pub struct Car {
    pub name: String,
    pub team: u8,
    pub number: u8,
    pub position: u8,
    /// The lap being driven, from 1.
    pub lap: u8,
    pub lap_distance_m: f64,
    /// Every lap done, in ms.
    pub laps_ms: Vec<u32>,
    pub gap_to_leader_ms: u32,
    /// 0 on track, 1 in the pit lane, 2 in the box.
    pub pit_status: u8,
    pub speed_kph: f64,
    pub fuel_kg: f64,
    /// RL, RR, FL, FR.
    pub wear_pct: [f64; 4],
    /// Visual compound id.
    pub compound: u8,
}

impl Car {
    pub fn new(name: &str, number: u8, position: u8) -> Self {
        Self {
            name: name.into(),
            team: 8,
            number,
            position,
            lap: 1,
            lap_distance_m: 0.0,
            laps_ms: Vec::new(),
            gap_to_leader_ms: 0,
            pit_status: 0,
            speed_kph: 250.0,
            fuel_kg: 100.0,
            wear_pct: [0.0; 4],
            compound: 17,
        }
    }
}

/// A session: the cars sit in slots 0, 1, ...
#[derive(Debug, Clone)]
pub struct Session {
    pub uid: u64,
    pub time_s: f32,
    pub player: u8,
    pub track_id: i8,
    pub track_length_m: u16,
    /// 15 is a race.
    pub session_type: u8,
    pub total_laps: u8,
    pub safety_car: u8,
    pub cars: Vec<Car>,
}

impl Session {
    pub fn race(cars: Vec<Car>) -> Self {
        Self {
            uid: 0x1234_5678_9abc_def0,
            time_s: 0.0,
            player: 0,
            track_id: 13,
            track_length_m: 5807,
            session_type: 15,
            total_laps: 10,
            safety_car: 0,
            cars,
        }
    }

    fn wrap(&self, packet_id: u8, body: &[u8]) -> Vec<u8> {
        packet(packet_id, self.uid, self.time_s, self.player, body)
    }

    pub fn session(&self) -> Vec<u8> {
        let mut w = Writer::new(&SESSION);
        w.set("weather", 1.0)
            .set("trackTemperature", 34.0)
            .set("airTemperature", 24.0)
            .set("totalLaps", f64::from(self.total_laps))
            .set("trackLength", f64::from(self.track_length_m))
            .set("sessionType", f64::from(self.session_type))
            .set("trackId", f64::from(self.track_id))
            .set("sessionTimeLeft", 3600.0 - f64::from(self.time_s))
            .set("sessionDuration", 3600.0)
            .set("pitSpeedLimit", 80.0)
            .set("safetyCarStatus", f64::from(self.safety_car))
            .set("timeOfDay", 900.0)
            .set("numSafetyCarPeriods", 1.0)
            .set("numVirtualSafetyCarPeriods", 2.0)
            .set("sector2LapDistanceStart", 1900.0)
            .set("sector3LapDistanceStart", 3900.0);
        self.wrap(id::SESSION, &w.bytes)
    }

    pub fn lap_data(&self) -> Vec<u8> {
        let mut w = Writer::new(&LAP_DATA);
        for (i, c) in self.cars.iter().enumerate() {
            let mut l = Writer::new(&LAP);
            l.set(
                "lastLapTimeInMS",
                f64::from(c.laps_ms.last().copied().unwrap_or(0)),
            )
            .set("currentLapTimeInMS", 1000.0)
            .set(
                "deltaToRaceLeaderMSPart",
                f64::from(c.gap_to_leader_ms % 60_000),
            )
            .set(
                "deltaToRaceLeaderMinutesPart",
                f64::from(c.gap_to_leader_ms / 60_000),
            )
            .set("lapDistance", c.lap_distance_m)
            .set("carPosition", f64::from(c.position))
            .set("currentLapNum", f64::from(c.lap))
            .set("pitStatus", f64::from(c.pit_status))
            .set("driverStatus", 4.0)
            .set("resultStatus", 2.0);
            w.sub("lapData", i, &l);
        }
        w.set("timeTrialPBCarIdx", 255.0)
            .set("timeTrialRivalCarIdx", 255.0);
        self.wrap(id::LAP_DATA, &w.bytes)
    }

    pub fn participants(&self) -> Vec<u8> {
        let mut w = Writer::new(&PARTICIPANTS);
        w.set("numActiveCars", self.cars.len() as f64);
        for (i, c) in self.cars.iter().enumerate() {
            let mut p = Writer::new(&PARTICIPANT);
            p.set(
                "aiControlled",
                if i == usize::from(self.player) {
                    0.0
                } else {
                    1.0
                },
            )
            .set("teamId", f64::from(c.team))
            .set("raceNumber", f64::from(c.number))
            .text("name", &c.name);
            w.sub("participants", i, &p);
        }
        self.wrap(id::PARTICIPANTS, &w.bytes)
    }

    pub fn telemetry(&self) -> Vec<u8> {
        let mut w = Writer::new(&CAR_TELEMETRY);
        for (i, c) in self.cars.iter().enumerate() {
            let mut t = Writer::new(&TELEMETRY);
            t.set("speed", c.speed_kph)
                .set("throttle", 1.0)
                .set("gear", 7.0)
                .set("engineRPM", 11_000.0)
                .set_all("brakesTemperature", &[500.0, 510.0, 620.0, 630.0])
                .set_all("tyresSurfaceTemperature", &[95.0, 96.0, 100.0, 101.0])
                .set_all("tyresInnerTemperature", &[105.0, 106.0, 110.0, 111.0])
                .set("engineTemperature", 105.0)
                .set_all("tyresPressure", &[21.0, 21.0, 23.0, 23.0]);
            w.sub("carTelemetryData", i, &t);
        }
        w.set("mfdPanelIndex", 255.0);
        self.wrap(id::CAR_TELEMETRY, &w.bytes)
    }

    pub fn status(&self) -> Vec<u8> {
        let mut w = Writer::new(&CAR_STATUS);
        for (i, c) in self.cars.iter().enumerate() {
            let mut s = Writer::new(&STATUS);
            s.set("tractionControl", 0.0)
                .set("antiLockBrakes", 0.0)
                .set("fuelMix", 1.0)
                .set("frontBrakeBias", 56.0)
                .set("fuelInTank", c.fuel_kg)
                .set("fuelCapacity", 110.0)
                .set("fuelRemainingLaps", 2.5)
                .set("maxRPM", 13_000.0)
                .set("maxGears", 8.0)
                .set("drsAllowed", 1.0)
                .set("actualTyreCompound", 18.0)
                .set("visualTyreCompound", f64::from(c.compound))
                .set("tyresAgeLaps", 3.0)
                .set("ersStoreEnergy", 3.0e6)
                .set("ersDeployMode", 1.0);
            w.sub("carStatusData", i, &s);
        }
        self.wrap(id::CAR_STATUS, &w.bytes)
    }

    pub fn damage(&self) -> Vec<u8> {
        let mut w = Writer::new(&CAR_DAMAGE);
        for (i, c) in self.cars.iter().enumerate() {
            let mut d = Writer::new(&DAMAGE);
            d.set_all("tyresWear", &c.wear_pct);
            w.sub("carDamageData", i, &d);
        }
        self.wrap(id::CAR_DAMAGE, &w.bytes)
    }

    pub fn setups(&self) -> Vec<u8> {
        let mut w = Writer::new(&CAR_SETUPS);
        let mut s = Writer::new(&SETUP);
        s.set("frontWing", 25.0)
            .set("rearWing", 22.0)
            .set("onThrottle", 50.0)
            .set("brakeBias", 56.0)
            .set("frontCamber", -3.5)
            .set("frontLeftTyrePressure", 29.5)
            .set("fuelLoad", 100.0);
        w.sub("carSetupData", usize::from(self.player), &s);
        self.wrap(id::CAR_SETUPS, &w.bytes)
    }

    pub fn motion_ex(&self) -> Vec<u8> {
        let mut w = Writer::new(&MOTION_EX);
        let v = self.cars[usize::from(self.player)].speed_kph / 3.6;
        w.set_all("wheelSpeed", &[v; 4])
            .set_all("wheelVertForce", &[3000.0, 3000.0, 2500.0, 2500.0])
            .set_all("wheelCamber", &[-0.02, -0.02, -0.05, -0.05]);
        self.wrap(id::MOTION_EX, &w.bytes)
    }

    /// The laps car `slot` has done, and the one being driven.
    pub fn history(&self, slot: usize) -> Vec<u8> {
        let c = &self.cars[slot];
        let mut w = Writer::new(&SESSION_HISTORY);
        let mut best = (0, u32::MAX);
        for (n, ms) in c.laps_ms.iter().enumerate() {
            let s1 = ms / 3;
            let mut l = Writer::new(&LAP_HISTORY);
            l.set("lapTimeInMS", f64::from(*ms))
                .set("sector1TimeMSPart", f64::from(s1))
                .set("sector2TimeMSPart", f64::from(s1))
                .set("sector3TimeMSPart", f64::from(ms - 2 * s1))
                .set("lapValidBitFlags", 15.0);
            w.sub("lapHistoryData", n, &l);
            if *ms < best.1 {
                best = (n + 1, *ms);
            }
        }
        let best = if best.0 == 0 { 0.0 } else { best.0 as f64 };
        w.set("carIdx", slot as f64)
            .set("numLaps", (c.laps_ms.len() + 1) as f64)
            .set("numTyreStints", 1.0)
            .set("bestLapTimeLapNum", best)
            .set("bestSector1LapNum", best)
            .set("bestSector2LapNum", best)
            .set("bestSector3LapNum", best);
        self.wrap(id::SESSION_HISTORY, &w.bytes)
    }

    pub fn event(&self, code: &str, details: &[u8]) -> Vec<u8> {
        let mut w = Writer::new(&EVENT);
        // A four-letter code fills its field: no NUL.
        w.raw("eventStringCode", code.as_bytes())
            .raw("eventDetails", details);
        self.wrap(id::EVENT, &w.bytes)
    }

    /// Everything the game sends, lap data last (it makes the frame).
    pub fn packets(&self) -> Vec<Vec<u8>> {
        let mut v = vec![
            self.session(),
            self.participants(),
            self.telemetry(),
            self.status(),
            self.damage(),
            self.setups(),
            self.motion_ex(),
        ];
        v.extend((0..self.cars.len()).map(|i| self.history(i)));
        v.push(self.lap_data());
        v
    }
}
