//! Beispiel-Messung als echte imc-RAW-Datei: Lagerschwingung mit Außenringschaden,
//! Tachosignal, Netzspannung/-strom mit Oberschwingungen, Dehnung und Temperatur.
//!
//! Die Kanäle nutzen bewusst unterschiedliche Zeiteinheiten (ms und s),
//! Ganzzahl-Rohdaten mit Skalierfaktor/Offset und unterschiedliche Abtastraten –
//! genau die Fälle, die in der alten Python-Version falsch gelesen wurden.

use std::f64::consts::PI;

use crate::io::imc::writer::{ImcBuilder, TestChannel, TestData};

/// Lagerdaten der Demo (Rillenkugellager 6205)
pub const DEMO_SHAFT_HZ: f64 = 24.5;
pub const DEMO_BALLS: f64 = 9.0;
pub const DEMO_BALL_D: f64 = 7.94;
pub const DEMO_PITCH_D: f64 = 39.04;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (u1, u2) = (self.next().max(1e-12), self.next());
        (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }
}

/// Erzeugt die Demo-Datei (ca. 1 MB).
pub fn demo_raw() -> Vec<u8> {
    let mut rng = Rng(0x5EED_1234_ABCD_9876);
    let duration = 4.0;

    // 1) Lagerbeschleunigung: 20 kHz, Zeiteinheit ms, int16 mit 1 mg/Digit
    let fs_v = 20_000.0;
    let n_v = (duration * fs_v) as usize;
    let r = DEMO_BALL_D / DEMO_PITCH_D;
    let bpfo = DEMO_BALLS / 2.0 * DEMO_SHAFT_HZ * (1.0 - r);
    let mut accel = vec![0.0; n_v];
    for (i, a) in accel.iter_mut().enumerate() {
        let t = i as f64 / fs_v;
        *a = 0.35 * (2.0 * PI * DEMO_SHAFT_HZ * t).sin() // Unwucht 1×
            + 0.12 * (2.0 * PI * 2.0 * DEMO_SHAFT_HZ * t + 0.4).sin() // Ausrichtung 2×
            + 0.05 * rng.gauss();
    }
    // Stöße mit BPFO regen eine Strukturresonanz bei 3,2 kHz an
    let mut t_hit = 0.003;
    while t_hit < duration {
        let i0 = (t_hit * fs_v) as usize;
        for k in 0..400 {
            if i0 + k >= n_v {
                break;
            }
            let tt = k as f64 / fs_v;
            accel[i0 + k] += 1.4 * (-tt * 900.0).exp() * (2.0 * PI * 3200.0 * tt).sin();
        }
        t_hit += 1.0 / bpfo * (1.0 + 0.002 * rng.gauss());
    }
    let accel_i16: Vec<i16> = accel.iter().map(|g| (g / 0.001).round().clamp(-32768.0, 32767.0) as i16).collect();

    // 2) Tacho: 1 Impuls je Umdrehung, 5 V, gleiche Abtastung (ms)
    let tacho: Vec<f32> = (0..n_v)
        .map(|i| {
            let rev = i as f64 / fs_v * DEMO_SHAFT_HZ;
            if rev.fract() < 0.08 { 5.0 } else { 0.02 * rng.gauss() as f32 as f64 }
        } as f32)
        .collect();

    // 3) Netz: 10 kHz, Zeiteinheit s. Spannung mit 3 % 5. Harmonischer, Strom 25° nacheilend + 8 % 3. Harmonische
    let fs_e = 10_000.0;
    let n_e = (duration * fs_e) as usize;
    let f_net = 50.02;
    let (mut u, mut cur) = (Vec::with_capacity(n_e), Vec::with_capacity(n_e));
    for i in 0..n_e {
        let w = 2.0 * PI * f_net * i as f64 / fs_e;
        u.push((230.0 * 2f64.sqrt() * (w.sin() + 0.03 * (5.0 * w).sin()) + 0.4 * rng.gauss()) as f32);
        let phi = 25f64.to_radians();
        cur.push((12.0 * 2f64.sqrt() * ((w - phi).sin() + 0.08 * (3.0 * (w - phi)).sin()) + 0.03 * rng.gauss()) as f32);
    }

    // 4) Dehnung: 1 kHz, int16 mit 0,05 µm/m je Digit und Offset 120 µm/m (Nullpunkt)
    let fs_s = 1000.0;
    let n_s = (duration * fs_s) as usize;
    let mut level = 0.0;
    let strain: Vec<i16> = (0..n_s)
        .map(|i| {
            if i % 250 == 0 {
                level = 300.0 * (rng.next() - 0.5);
            }
            let t = i as f64 / fs_s;
            let v = level + 180.0 * (2.0 * PI * 7.0 * t).sin() + 40.0 * (2.0 * PI * 31.0 * t).sin() + 4.0 * rng.gauss();
            ((v - 120.0) / 0.05).round().clamp(-32768.0, 32767.0) as i16
        })
        .collect();

    // 5) Temperatur: 10 Hz (dx = 100 ms), Aufheizung
    let temp: Vec<f32> = (0..40)
        .map(|i| (23.0 + 18.0 * (1.0 - (-(i as f64) / 15.0).exp()) + 0.05 * rng.gauss()) as f32)
        .collect();

    ImcBuilder::new()
        .channel(TestChannel {
            name: "Beschleunigung Lager".into(),
            unit: "g".into(),
            dx: 1000.0 / fs_v,
            x_unit: "ms".into(),
            data: TestData::I16(accel_i16),
            factor: 0.001,
            offset: 0.0,
            transform: true,
            ..Default::default()
        })
        .channel(TestChannel {
            name: "Tacho".into(),
            unit: "V".into(),
            dx: 1000.0 / fs_v,
            x_unit: "ms".into(),
            data: TestData::F32(tacho),
            ..Default::default()
        })
        .channel(TestChannel {
            name: "Spannung L1".into(),
            unit: "V".into(),
            dx: 1.0 / fs_e,
            x_unit: "s".into(),
            data: TestData::F32(u),
            ..Default::default()
        })
        .channel(TestChannel {
            name: "Strom L1".into(),
            unit: "A".into(),
            dx: 1.0 / fs_e,
            x_unit: "s".into(),
            data: TestData::F32(cur),
            ..Default::default()
        })
        .channel(TestChannel {
            name: "Dehnung DMS1".into(),
            unit: "µm/m".into(),
            dx: 1.0,
            x_unit: "ms".into(),
            data: TestData::I16(strain),
            factor: 0.05,
            offset: 120.0,
            transform: true,
            ..Default::default()
        })
        .channel(TestChannel {
            name: "Temperatur Lager".into(),
            unit: "°C".into(),
            dx: 100.0,
            x_unit: "ms".into(),
            data: TestData::F32(temp),
            ..Default::default()
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_reads_back_with_correct_units_and_rates() {
        let (ds, rep) = crate::io::imc::read_bytes(&demo_raw()).unwrap();
        assert_eq!(ds.channels.len(), 6);
        let fs: Vec<f64> = rep.iter().map(|r| r.sample_rate_hz.unwrap()).collect();
        for (got, want) in fs.iter().zip([20_000.0, 20_000.0, 10_000.0, 10_000.0, 1000.0, 10.0]) {
            assert!((got - want).abs() < 1e-6 * want, "fs {got} statt {want}");
        }
        // Skalierung: g-Werte und Dehnung mit Offset
        let a = &ds.channels[0];
        assert_eq!(a.unit, "g");
        let peak = a.values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(peak > 0.5 && peak < 5.0, "Spitze {peak} g");
        let s = &ds.channels[4];
        let mean = s.values.iter().sum::<f64>() / s.values.len() as f64;
        assert!(mean.abs() < 100.0, "Dehnung Mittel {mean}");
        assert!((ds.channels[5].duration() - 3.9).abs() < 1e-9);
    }
}
