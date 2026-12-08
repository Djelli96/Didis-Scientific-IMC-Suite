//! Erzeugt IMC-RAW-Dateien – für Tests und zum Erstellen von Beispieldateien.
//! (Nicht Teil der Anwendung selbst.)

#[derive(Clone, Debug)]
pub enum TestData {
    I16(Vec<i16>),
    F32(Vec<f32>),
    F64(Vec<f64>),
}

impl Default for TestData {
    fn default() -> Self {
        TestData::F32(vec![])
    }
}

impl TestData {
    fn bytes(&self) -> (Vec<u8>, usize, i64, i64) {
        match self {
            TestData::I16(v) => (v.iter().flat_map(|x| x.to_le_bytes()).collect(), 2, 4, 16),
            TestData::F32(v) => (v.iter().flat_map(|x| x.to_le_bytes()).collect(), 4, 7, 32),
            TestData::F64(v) => (v.iter().flat_map(|x| x.to_le_bytes()).collect(), 8, 8, 64),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TestChannel {
    pub name: String,
    pub unit: String,
    pub dx: f64,
    pub x_unit: String,
    pub data: TestData,
    pub factor: f64,
    pub offset: f64,
    pub transform: bool,
    pub ring_offset_bytes: usize,
    /// XY-Kanal: X-Werte (float32) und deren Einheit
    pub x_data: Option<(Vec<f32>, String)>,
}

impl Default for TestChannel {
    fn default() -> Self {
        Self {
            name: "Kanal".into(),
            unit: "V".into(),
            dx: 0.001,
            x_unit: "s".into(),
            data: TestData::default(),
            factor: 1.0,
            offset: 0.0,
            transform: false,
            ring_offset_bytes: 0,
            x_data: None,
        }
    }
}

#[derive(Default)]
pub struct ImcBuilder {
    channels: Vec<TestChannel>,
}

impl ImcBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn channel(mut self, c: TestChannel) -> Self {
        self.channels.push(c);
        self
    }

    pub fn build(&self) -> Vec<u8> {
        let mut out = Vec::new();
        key(&mut out, "CF", 2, b"1");
        key(&mut out, "CK", 1, b"1,1");
        key(&mut out, "NO", 1, &[b"0,".as_slice(), &sized("ScientificSuite"), b",0,"].concat());
        key(&mut out, "CB", 1, &[b"1,".as_slice(), &sized("Gruppe"), b",0,"].concat());

        let mut payload: Vec<u8> = Vec::new();
        let mut buf_ref = 0i64;
        for c in &self.channels {
            let xy = c.x_data.is_some();
            key(&mut out, "CG", 1, format!("{},{},1", if xy { 2 } else { 1 }, if xy { 3 } else { 1 }).as_bytes());
            if !xy {
                let cd = [format!("{:.16E},1,", c.dx).into_bytes(), sized(&c.x_unit), b",0,0,0,0.0,1".to_vec()].concat();
                key(&mut out, "CD", 2, &cd);
            }
            key(&mut out, "NT", 1, b"7,12,2026,10,30,15.250");

            type ComponentBytes = (i64, Vec<u8>, usize, i64, i64, f64, f64, bool, String, usize);
            let mut comps: Vec<ComponentBytes> = Vec::new();
            let (b, w, f, bits) = c.data.bytes();
            comps.push((1, b, w, f, bits, c.factor, c.offset, c.transform, c.unit.clone(), c.ring_offset_bytes));
            if let Some((xv, xu)) = &c.x_data {
                let b: Vec<u8> = xv.iter().flat_map(|x| x.to_le_bytes()).collect();
                comps.push((2, b, 4, 7, 32, 1.0, 0.0, false, xu.clone(), 0));
            }
            for (idx, bytes, width, fmt, bits, factor, offset, transform, unit, ring) in comps {
                buf_ref += 1;
                let off = payload.len();
                payload.extend_from_slice(&bytes);
                key(&mut out, "CC", 1, format!("{idx},1").as_bytes());
                key(&mut out, "CP", 1, format!("{buf_ref},{width},{fmt},{bits},0,0,1,0").as_bytes());
                key(
                    &mut out,
                    "Cb",
                    1,
                    format!("1,0,{buf_ref},1,{off},{len},{ring},{len},1,{:.16E},{:.16E},", 0.0, 0.0, len = bytes.len()).as_bytes(),
                );
                let cr = [
                    format!("{},{:.16E},{:.16E},1,", if transform { 1 } else { 0 }, factor, offset).into_bytes(),
                    sized(&unit),
                ]
                .concat();
                key(&mut out, "CR", 1, &cr);
            }
            let cn = [b"0,0,0,".as_slice(), &sized(&c.name), b",", &sized("")].concat();
            key(&mut out, "CN", 1, &cn);
        }
        let cs = [b"1,".as_slice(), &payload].concat();
        key(&mut out, "CS", 1, &cs);
        out
    }
}

/// Längenpräfixierter Text (Windows-1252 kodiert)
fn sized(s: &str) -> Vec<u8> {
    let (bytes, _, _) = encoding_rs::WINDOWS_1252.encode(s);
    [format!("{},", bytes.len()).into_bytes(), bytes.into_owned()].concat()
}

fn key(out: &mut Vec<u8>, name: &str, version: u32, content: &[u8]) {
    out.extend_from_slice(format!("|{name},{version},{},", content.len()).as_bytes());
    out.extend_from_slice(content);
    out.push(b';');
    out.extend_from_slice(b"\r\n");
}
