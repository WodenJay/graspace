use rodio::OutputStreamBuilder;
use std::{
    io::Cursor,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

const CUE: &[u8] = include_bytes!("../sounds/done.mp3");

#[derive(Default)]
pub enum Cooldown {
    #[default]
    Ready,
    Starting(Receiver<Instant>),
    Playing(Instant),
}

impl Cooldown {
    pub fn request(&mut self, now: Instant, play: impl FnOnce(&'static [u8], Sender<Instant>)) {
        if let Self::Starting(started) = self {
            match started.try_recv() {
                Ok(at) => *self = Self::Playing(at),
                Err(TryRecvError::Empty) => return,
                // Opening the device failed. There is no playback to throttle.
                Err(TryRecvError::Disconnected) => {}
            }
        }
        if matches!(self, Self::Playing(at) if now.duration_since(*at) < Duration::from_secs(1)) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        *self = Self::Starting(rx);
        play(CUE, tx);
    }
}

// Opening the device and playing audio must never hold up agent observation.
pub fn play(clip: &'static [u8], started: Sender<Instant>) {
    let _ = std::thread::Builder::new().spawn(move || {
        let Ok(mut stream) = OutputStreamBuilder::open_default_stream() else {
            return;
        };
        stream.log_on_drop(false);
        if let Ok(sink) = rodio::play(stream.mixer(), Cursor::new(clip)) {
            let _ = started.send(Instant::now());
            sink.sleep_until_end();
        }
    });
}

#[test]
fn bundled_cue_decodes_without_a_device() {
    assert!(
        rodio::Decoder::try_from(Cursor::new(CUE))
            .unwrap()
            .any(|sample| sample.abs() > 0.01)
    );
}

#[test]
fn cooldown_starts_when_the_device_is_ready() {
    let mut cooldown = Cooldown::default();
    let now = Instant::now();
    let mut opening = None;
    cooldown.request(now, |_, tx| opening = Some(tx));
    let start = now + Duration::from_secs(2);
    cooldown.request(start, |_, _| panic!("already opening"));
    opening.unwrap().send(start).unwrap();
    cooldown.request(start + Duration::from_millis(999), |_, _| {
        panic!("too soon")
    });
    let mut played = false;
    cooldown.request(start + Duration::from_secs(1), |_, _| played = true);
    assert!(played);
}
