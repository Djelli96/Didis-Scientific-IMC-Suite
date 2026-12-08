//! Receive a single, read-only measurement preview over localhost.

use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, BufRead, BufReader, Read},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

const MAX_CHANNELS: usize = 64;
const DISPLAY_SAMPLES: usize = 8192;
const MAX_CHUNK: usize = 65_536;
const MAX_FRAME: usize = 4 * 1024 * 1024;
const MAX_TRIGGERS: usize = 128;

#[derive(Clone, Debug, Default)]
pub enum StreamState {
    #[default]
    Waiting,
    Connected,
    Receiving,
    Finished,
    Disconnected,
    Stopped,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct PreviewChannel {
    pub name: String,
    pub unit: String,
    pub x_unit: String,
    pub points: VecDeque<[f64; 2]>,
    pub received: usize,
    pub missing: usize,
    expected: Option<usize>,
    next: usize,
    time_axis: bool,
    done: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StreamPreview {
    pub state: StreamState,
    pub mode: String,
    pub source: String,
    pub channels: BTreeMap<usize, PreviewChannel>,
    pub triggers: VecDeque<(Option<usize>, String)>,
    declared: usize,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Started {
        protocol: u32,
        mode: String,
        source: String,
        channels: usize,
        trigger_time: Option<String>,
    },
    Channel {
        id: usize,
        name: String,
        unit: String,
        x_unit: String,
        x_is_time: bool,
        samples: Option<usize>,
        trigger_time: Option<String>,
    },
    Samples {
        channel: usize,
        start: usize,
        x: Vec<f64>,
        #[serde(with = "crate::data::metadata::samples")]
        y: Vec<f64>,
    },
    Trigger {
        channel: Option<usize>,
        timestamp: String,
    },
    ChannelFinished {
        channel: usize,
    },
    Finished {
        channels: usize,
    },
}

impl StreamPreview {
    fn apply(&mut self, event: Event) -> Result<()> {
        if let Event::Started {
            protocol,
            mode,
            source,
            channels,
            trigger_time,
        } = event
        {
            ensure!(
                matches!(self.state, StreamState::Connected),
                tr!("Doppelter Stream-Start", "Duplicate stream start")
            );
            ensure!(
                protocol == 1,
                tr_fmt!("Nicht unterstütztes Vorschauprotokoll: {protocol}", "Unsupported preview protocol: {protocol}")
            );
            ensure!(
                (1..=MAX_CHANNELS).contains(&channels),
                tr_fmt!(
                    "Die Vorschau benötigt 1 bis {MAX_CHANNELS} Kanäle",
                    "Preview requires between 1 and {MAX_CHANNELS} channels"
                )
            );
            validate_preview_trigger(trigger_time.as_deref())?;
            self.mode = mode;
            self.source = source;
            self.declared = channels;
            if let Some(timestamp) = trigger_time {
                self.push_trigger(None, timestamp);
            }
            self.state = StreamState::Receiving;
            return Ok(());
        }
        ensure!(
            matches!(self.state, StreamState::Receiving),
            tr!("Stream-Start vor Messdaten erwartet", "Expected stream start before data")
        );
        match event {
            Event::Started { .. } => unreachable!(),
            Event::Channel {
                id,
                name,
                unit,
                x_unit,
                x_is_time,
                samples,
                trigger_time,
            } => {
                ensure!(
                    self.channels.len() < self.declared && !self.channels.contains_key(&id),
                    tr_fmt!("Unerwarteter oder doppelter Kanal {id}", "Unexpected or duplicate channel {id}")
                );
                validate_preview_trigger(trigger_time.as_deref())?;
                self.channels.insert(
                    id,
                    PreviewChannel {
                        name,
                        unit,
                        x_unit,
                        points: VecDeque::new(),
                        received: 0,
                        missing: 0,
                        expected: samples,
                        next: 0,
                        time_axis: x_is_time,
                        done: false,
                    },
                );
                if let Some(timestamp) = trigger_time {
                    self.push_trigger(Some(id), timestamp);
                }
            }
            Event::Samples { channel, start, x, y } => {
                ensure!(
                    !x.is_empty() && x.len() == y.len() && x.len() <= MAX_CHUNK,
                    tr!("Ungültige Größe des Vorschau-Blocks", "Invalid preview chunk length")
                );
                ensure!(
                    x.iter().all(|value| value.is_finite()),
                    tr!("Nicht endliche X-Koordinate in der Vorschau", "Non-finite preview X coordinate")
                );
                let trace = self.channels.get_mut(&channel).context(tr!(
                    "Werte verweisen auf einen nicht deklarierten Kanal",
                    "Samples reference an undeclared channel"
                ))?;
                ensure!(
                    !trace.done && start >= trace.next,
                    tr!("Doppelte oder falsch sortierte Vorschauwerte", "Duplicate or out-of-order preview samples")
                );
                let end = start
                    .checked_add(x.len())
                    .context(tr!("Indexüberlauf in der Vorschau", "Preview index overflow"))?;
                ensure!(
                    trace.expected.is_none_or(|expected| end <= expected),
                    tr!("Vorschau enthält mehr Werte als angekündigt", "Preview exceeds the declared sample count")
                );
                if trace.time_axis {
                    ensure!(
                        trace.points.back().is_none_or(|last| last[0] < x[0]) && x.windows(2).all(|pair| pair[0] < pair[1]),
                        tr!(
                            "Zeitkoordinaten der Vorschau müssen streng steigen",
                            "Preview time coordinates must be strictly increasing"
                        )
                    );
                }
                if start > trace.next {
                    // Keep the displayed line from spanning a missing block.
                    trace.points.push_back([x[0], f64::NAN]);
                }
                trace.missing += start - trace.next;
                trace.received += x.len();
                trace.next = end;
                // Keep only the tail, even when a sender transmits a large chunk.
                let skip = x.len().saturating_sub(DISPLAY_SAMPLES);
                let remove = (trace.points.len() + x.len() - skip).saturating_sub(DISPLAY_SAMPLES);
                trace.points.drain(..remove);
                trace.points.extend(x.into_iter().zip(y).skip(skip).map(|(x, y)| [x, y]));
            }
            Event::Trigger { channel, timestamp } => {
                ensure!(
                    channel.is_none_or(|id| self.channels.contains_key(&id)),
                    tr!(
                        "Trigger verweist auf einen nicht deklarierten Kanal",
                        "Trigger references an undeclared channel"
                    )
                );
                validate_preview_trigger(Some(&timestamp))?;
                self.push_trigger(channel, timestamp);
            }
            Event::ChannelFinished { channel } => {
                let trace = self
                    .channels
                    .get_mut(&channel)
                    .context(tr!("Unbekannter abgeschlossener Kanal", "Unknown completed channel"))?;
                ensure!(!trace.done, tr!("Doppelter Kanalabschluss", "Duplicate channel completion"));
                if let Some(expected) = trace.expected {
                    trace.missing += expected - trace.next;
                }
                trace.done = true;
            }
            Event::Finished { channels } => {
                ensure!(
                    channels == self.declared && self.channels.len() == channels && self.channels.values().all(|channel| channel.done),
                    tr!(
                        "Vorschau beendet, bevor alle Kanäle abgeschlossen waren",
                        "Preview ended before all channels were completed"
                    )
                );
                self.state = StreamState::Finished;
            }
        }
        Ok(())
    }

    fn push_trigger(&mut self, channel: Option<usize>, timestamp: String) {
        if self.triggers.len() == MAX_TRIGGERS {
            self.triggers.pop_front();
        }
        self.triggers.push_back((channel, timestamp));
    }
}

fn validate_preview_trigger(timestamp: Option<&str>) -> Result<()> {
    if let Some(timestamp) = timestamp {
        chrono::DateTime::parse_from_rfc3339(timestamp).context(tr!("Ungültiger Triggerzeitstempel", "Invalid trigger timestamp"))?;
    }
    Ok(())
}

pub struct PreviewListener {
    state: Arc<Mutex<StreamPreview>>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl PreviewListener {
    /// Bind only localhost; use port zero to request a free port in tests.
    pub fn bind(port: u16) -> Result<Self> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let state = Arc::new(Mutex::new(StreamPreview::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let shared_state = Arc::clone(&state);
        let shared_stop = Arc::clone(&stop);
        let language = crate::locale::Language::current();
        thread::Builder::new().name("measurement-preview".into()).spawn(move || {
            language.set();
            let result = run_listener(listener, &shared_state, &shared_stop);
            if let Ok(mut state) = shared_state.lock() {
                match result {
                    Err(error) => state.state = StreamState::Error(format!("{error:#}")),
                    Ok(()) if shared_stop.load(Ordering::Relaxed) => state.state = StreamState::Stopped,
                    Ok(()) if !matches!(state.state, StreamState::Finished) => state.state = StreamState::Disconnected,
                    Ok(()) => {}
                }
            }
        })?;
        Ok(Self { state, stop, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> StreamPreview {
        self.state.lock().expect("preview thread panicked").clone()
    }
}

impl Drop for PreviewListener {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_listener(listener: TcpListener, state: &Mutex<StreamPreview>, stop: &AtomicBool) -> Result<()> {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((socket, _)) => {
                // A connection owns exactly one preview session.
                drop(listener);
                state.lock().expect("preview mutex poisoned").state = StreamState::Connected;
                return receive(socket, state, stop);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(25)),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn receive(socket: TcpStream, state: &Mutex<StreamPreview>, stop: &AtomicBool) -> Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;
    let mut reader = BufReader::new(socket);
    let mut line = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let remaining = (MAX_FRAME + 1 - line.len()) as u64;
        match (&mut reader).take(remaining).read_until(b'\n', &mut line) {
            Ok(0) if line.is_empty() => break,
            Ok(_) => {
                ensure!(
                    line.len() <= MAX_FRAME && line.ends_with(b"\n"),
                    tr!("Unvollständiger oder zu großer Vorschaueintrag", "Incomplete or oversized preview record")
                );
                let event = serde_json::from_slice(&line).context(tr!("Ungültiges JSON-Vorschauereignis", "Invalid preview JSON event"))?;
                line.clear();
                let mut preview = state.lock().expect("preview mutex poisoned");
                preview.apply(event)?;
                if matches!(preview.state, StreamState::Finished) {
                    break;
                }
            }
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                ensure!(line.len() <= MAX_FRAME, tr!("Vorschaueintrag ist zu groß", "Oversized preview record"));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, time::Instant};

    #[test]
    fn loopback_stream_tracks_missing_blocks_and_incomplete_disconnect() {
        let server = PreviewListener::bind(0).unwrap();
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).unwrap();
        for line in [
            r#"{"event":"started","protocol":1,"mode":"simulation","source":"demo","channels":1}"#,
            r#"{"event":"channel","id":0,"name":"I","unit":"A","x_unit":"s","x_is_time":true}"#,
            r#"{"event":"samples","channel":0,"start":0,"x":[0.0,1.0],"y":[3.0,4.0]}"#,
            r#"{"event":"samples","channel":0,"start":3,"x":[3.0],"y":[null]}"#,
            r#"{"event":"trigger","channel":0,"timestamp":"2026-01-01T00:00:00Z"}"#,
        ] {
            writeln!(client, "{line}").unwrap();
        }
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let result = server.snapshot();
            if matches!(result.state, StreamState::Disconnected) {
                assert_eq!(result.channels[&0].received, 3);
                assert_eq!(result.channels[&0].missing, 1);
                assert!(result.channels[&0].points.back().unwrap()[1].is_nan());
                assert_eq!(result.triggers.len(), 1);
                break;
            }
            assert!(Instant::now() < deadline, "{result:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn preview_trims_large_chunks_and_does_not_accept_reordered_samples() {
        let mut preview = StreamPreview {
            state: StreamState::Connected,
            ..Default::default()
        };
        for line in [
            r#"{"event":"started","protocol":1,"mode":"external","source":"local","channels":1}"#,
            r#"{"event":"channel","id":0,"name":"I","unit":"A","x_unit":"s","x_is_time":true}"#,
        ] {
            preview.apply(serde_json::from_str(line).unwrap()).unwrap();
        }
        let count = DISPLAY_SAMPLES + 8;
        preview
            .apply(Event::Samples {
                channel: 0,
                start: 0,
                x: (0..count).map(|i| i as f64).collect(),
                y: vec![1.0; count],
            })
            .unwrap();
        assert_eq!(preview.channels[&0].points.len(), DISPLAY_SAMPLES);
        assert!(
            preview
                .apply(Event::Samples {
                    channel: 0,
                    start: 0,
                    x: vec![0.0],
                    y: vec![1.0]
                })
                .is_err()
        );
    }
}
#[test]
fn preview_rejects_malformed_start_and_channel_trigger_timestamps() {
    let mut preview = StreamPreview {
        state: StreamState::Connected,
        ..Default::default()
    };
    let invalid = r#"{"event":"started","protocol":1,"mode":"simulation","source":"demo","channels":1,"trigger_time":"yesterday"}"#;
    assert!(preview.apply(serde_json::from_str(invalid).unwrap()).is_err());
    assert!(matches!(preview.state, StreamState::Connected));
    let valid = r#"{"event":"started","protocol":1,"mode":"simulation","source":"demo","channels":1,"trigger_time":"2026-01-01T00:00:00Z"}"#;
    preview.apply(serde_json::from_str(valid).unwrap()).unwrap();
    let invalid = r#"{"event":"channel","id":0,"name":"I","unit":"A","x_unit":"s","x_is_time":true,"trigger_time":"yesterday"}"#;
    assert!(preview.apply(serde_json::from_str(invalid).unwrap()).is_err());
    assert!(preview.channels.is_empty());
    assert_eq!(preview.triggers.len(), 1);
}
