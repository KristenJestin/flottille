//! The sounds of a notification that rings (#1002, `docs/design.md`, §11): the short
//! ones committed under `assets/sounds/`, played by the daemon through the sound server
//! (PulseAudio's protocol, which PipeWire answers too) so that they sound when the window is
//! closed. Never by running `paplay` or `aplay`. Without a sound server the daemon says it once
//! and plays nothing.
//!
//! One client of the sound server serves every sound for the daemon's life: the library's client
//! keeps a thread that ends only once its server closes the connection, so a client made for
//! each sound would leave one behind each time. A sound is given [`PLAYS_WITHIN`]; one that rings
//! while another plays is dropped rather than queued, and a server that stalls holds no later
//! sound up. The desktop's own sound, which its server plays, follows the same rule
//! ([`Sounds::desktop_plays`]).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use flottille_core::notification_settings::sound_for;
use flottille_core::paths::Paths;

#[cfg(target_os = "linux")]
#[path = "sounds/pulse.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "sounds/none.rs"]
mod system;

/// The file of the daemon's configuration folder that chooses the sink: `backend = "fake"` and
/// `file = "<path>"` write each sound's name to that file instead of playing it. A test build's
/// alone (`cargo test` builds without optimisation, a release with): a user's file that asks for
/// it is not read, and no sound is lost to it.
const CHOICE: &str = "audio.toml";

/// How long a sound has to be played, its connection made: they last a second or so.
const PLAYS_WITHIN: Duration = Duration::from_secs(5);

/// How long the desktop's own sound is taken to last: its server does not say when it ends.
const DESKTOP_LASTS: Duration = Duration::from_secs(2);

macro_rules! wavs {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../assets/sounds/", $name, ".wav")).as_slice())),*]
    };
}

/// Each sound of `SOUNDS` and its file.
const WAVS: &[(&str, &[u8])] = wavs![
    "message",
    "soft",
    "toast",
    "ping",
    "instant",
    "letter",
    "question",
    "double-tap",
    "dutdut",
    "bell",
    "marimba",
    "pop",
    "vibraphone",
    "triad",
    "complete",
    "plugged-in",
    "going-up",
    "bright",
    "chime",
    "error",
    "warning",
    "battery-low",
    "going-down",
    "celesta",
];

/// The WAV file of a sound of `SOUNDS`. `DEFAULT_SOUND` is heard as the default of no kind in
/// particular, which is how one is heard when it is chosen.
fn wav(sound: &str) -> Option<&'static [u8]> {
    let sound = sound_for(sound, "");
    WAVS.iter()
        .find(|(name, _)| *name == sound)
        .map(|(_, wav)| *wav)
}

/// A WAV file's samples: mono, 16 bits, little endian.
#[derive(Debug, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub bytes: Vec<u8>,
}

impl Pcm {
    /// The samples of a canonical WAV file: its `fmt ` chunk says mono, 16 bits, PCM, and its
    /// `data` chunk holds the samples.
    pub fn of(wav: &[u8]) -> Option<Pcm> {
        if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
            return None;
        }
        let (mut at, mut rate, mut data) = (12, None, None);
        while at + 8 <= wav.len() {
            let id = &wav[at..at + 4];
            let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
            let body = wav.get(at + 8..at + 8 + size)?;
            match id {
                b"fmt " => {
                    let format = u16::from_le_bytes(body.get(0..2)?.try_into().ok()?);
                    let channels = u16::from_le_bytes(body.get(2..4)?.try_into().ok()?);
                    let bits = u16::from_le_bytes(body.get(14..16)?.try_into().ok()?);
                    if (format, channels, bits) != (1, 1, 16) {
                        return None;
                    }
                    rate = Some(u32::from_le_bytes(body.get(4..8)?.try_into().ok()?));
                }
                b"data" => data = Some(body.to_vec()),
                _ => {}
            }
            // Chunks are padded to an even size.
            at += 8 + size + (size & 1);
        }
        Some(Pcm {
            rate: rate?,
            bytes: data?,
        })
    }

    /// The same samples at `volume` (1 is as made), never past full scale.
    pub fn at(&self, volume: f32) -> Vec<u8> {
        self.bytes
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pair| {
                let sample = i16::from_le_bytes(*pair) as f32 * volume;
                (sample.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16).to_le_bytes()
            })
            .collect()
    }
}

enum Backend {
    /// The sound server of the user's session.
    System,
    /// A test's: each sound's name written to the file, one a line.
    Fake(PathBuf),
}

/// Plays the sounds.
pub struct Sounds {
    backend: Backend,
    /// Why there is no sound, once said.
    said: AtomicBool,
    /// The sound server's client while one plays, kept for the next: a second sound in the same
    /// instant is dropped rather than mixed into the first or queued behind it.
    playing: tokio::sync::Mutex<Option<system::Client>>,
    /// When the desktop was last asked to play its own sound.
    desktop: Mutex<Option<Instant>>,
    /// What was last said of the device, for Settings.
    why: Mutex<Option<String>>,
}

impl Sounds {
    pub fn open(paths: &Paths) -> Sounds {
        let backend = match (cfg!(debug_assertions), choice(paths)) {
            (true, Some(file)) => Backend::Fake(file),
            _ => Backend::System,
        };
        Sounds {
            backend,
            said: AtomicBool::new(false),
            playing: tokio::sync::Mutex::new(None),
            desktop: Mutex::new(None),
            why: Mutex::new(None),
        }
    }

    /// Whether the desktop may play its own sound now: not while a sound plays, its own or one of
    /// Flottille's. It is then taken to play.
    pub fn desktop_plays(&self) -> bool {
        let free = self.playing.try_lock().is_ok() && !self.desktop_is_playing();
        if free {
            *self.desktop.lock().unwrap() = Some(Instant::now());
        }
        free
    }

    /// The desktop played nothing after all.
    pub fn desktop_did_not(&self) {
        *self.desktop.lock().unwrap() = None;
    }

    fn desktop_is_playing(&self) -> bool {
        let last = *self.desktop.lock().unwrap();
        last.is_some_and(|at| at.elapsed() < DESKTOP_LASTS)
    }

    /// Why no sound is played, when it is the case.
    pub fn why_not(&self) -> Option<String> {
        self.why.lock().unwrap().clone()
    }

    /// Plays `sound` at `volume`, and says once, in the daemon's log, why when it cannot.
    pub async fn play(&self, sound: &str, volume: f32) {
        let Ok(mut client) = self.playing.try_lock() else {
            return;
        };
        if self.desktop_is_playing() {
            return;
        }
        let played = match &self.backend {
            Backend::Fake(file) => record(file, sound, volume),
            Backend::System => {
                let played = tokio::time::timeout(
                    PLAYS_WITHIN,
                    system::play(&mut client, sound, volume),
                )
                .await
                .unwrap_or_else(|_| {
                    Err(format!(
                        "no audio device: the sound server did not play a sound within {} s",
                        PLAYS_WITHIN.as_secs()
                    ))
                });
                // A client that failed, or is stuck, is not used again: the next sound makes
                // another.
                if played.is_err() {
                    *client = None;
                }
                played
            }
        };
        match played {
            Ok(()) => {
                self.said.store(false, Ordering::Relaxed);
                *self.why.lock().unwrap() = None;
            }
            Err(why) => {
                *self.why.lock().unwrap() = Some(why.clone());
                if !self.said.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "flottille daemon: {why}: notifications make no sound until a sound \
                         server answers"
                    );
                }
            }
        }
    }
}

fn choice(paths: &Paths) -> Option<PathBuf> {
    let document = std::fs::read_to_string(paths.config.join(CHOICE))
        .ok()?
        .parse::<toml_edit::DocumentMut>()
        .ok()?;
    match document.get("backend")?.as_str()? {
        "fake" => Some(PathBuf::from(document.get("file")?.as_str()?)),
        _ => None,
    }
}

/// One line a sound: its name, and the volume when it is not full (`message 0.5`).
fn record(file: &std::path::Path, sound: &str, volume: f32) -> Result<(), String> {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut file| match volume < 1.0 {
            true => writeln!(file, "{sound} {volume}"),
            false => writeln!(file, "{sound}"),
        })
        .map_err(|error| format!("the fake sink cannot be written: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::notification_settings::{DEFAULT_SOUND, SOUNDS};

    #[test]
    fn each_sound_of_the_list_is_embedded_and_is_a_short_mono_16_bit_wav() {
        let listed: Vec<&str> = SOUNDS.iter().map(|(name, _)| *name).collect();
        let embedded: Vec<&str> = WAVS.iter().map(|(name, _)| *name).collect();
        assert_eq!(embedded, listed);
        for (at, (sound, file)) in WAVS.iter().enumerate() {
            let twice = WAVS[..at].iter().find(|(_, other)| other == file);
            assert!(twice.is_none(), "{sound} is listed twice");
        }
        for sound in listed {
            // `of` refuses what is not mono, 16 bits.
            let pcm = Pcm::of(wav(sound).unwrap()).expect("a WAV file");
            assert_eq!(pcm.rate, 44_100, "{sound}");
            let samples = pcm.bytes.len() / 2;
            let seconds = samples as f32 / pcm.rate as f32;
            assert!(seconds > 0.1 && seconds < 2.5, "{sound} lasts {seconds} s");
        }
    }

    /// What is shipped is the 24 sounds, the licence of the nine that need it and the README that
    /// says who made each: nothing of another set stays beside them.
    #[test]
    fn the_folder_holds_the_sounds_their_credits_and_the_licence_and_nothing_else() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sounds");
        let mut files: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        let mut expected: Vec<String> =
            WAVS.iter().map(|(name, _)| format!("{name}.wav")).collect();
        expected.extend(["README.md".into(), "woodenbeaver-LICENSE".into()]);
        expected.sort();
        assert_eq!(files, expected);
        let readme = std::fs::read_to_string(folder.join("README.md")).unwrap();
        for (name, _) in WAVS {
            assert!(readme.contains(&format!("`{name}`")), "{name} is credited");
        }
        for said in [
            "CC0-1.0",
            "CC BY-SA 3.0",
            "Mads Rosendahl",
            "Stefan Mertens",
        ] {
            assert!(readme.contains(said), "{said}");
        }
    }

    /// A sound's loudness in LUFS as ITU-R BS.1770 weights it (the K filter: a high shelf, then a
    /// high pass), of the loudest 200 ms of it; and its peak, from 0 to 1.
    fn loudness(pcm: &Pcm) -> (f64, f64) {
        fn biquad(x: &[f64], b: [f64; 3], a: [f64; 2]) -> Vec<f64> {
            let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
            x.iter()
                .map(|&v| {
                    let y = b[0] * v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                    (x2, x1, y2, y1) = (x1, v, y1, y);
                    y
                })
                .collect()
        }
        let rate = f64::from(pcm.rate);
        let samples: Vec<f64> = (pcm.bytes.as_chunks::<2>().0)
            .iter()
            .map(|pair| f64::from(i16::from_le_bytes(*pair)) / 32768.0)
            .collect();
        let peak = samples.iter().fold(0.0, |peak: f64, v| peak.max(v.abs()));
        let shelf = {
            let (f0, gain, q) = (
                1681.974450955533_f64,
                3.999843853973347_f64,
                0.7071752369554196,
            );
            let k = (std::f64::consts::PI * f0 / rate).tan();
            let (vh, vb) = (
                10f64.powf(gain / 20.0),
                10f64.powf(gain / 20.0).powf(0.4996667741545416),
            );
            let a0 = 1.0 + k / q + k * k;
            (
                [
                    (vh + vb * k / q + k * k) / a0,
                    2.0 * (k * k - vh) / a0,
                    (vh - vb * k / q + k * k) / a0,
                ],
                [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            )
        };
        let high_pass = {
            let (f0, q) = (38.13547087602444_f64, 0.5003270373238773);
            let k = (std::f64::consts::PI * f0 / rate).tan();
            let a0 = 1.0 + k / q + k * k;
            (
                [1.0, -2.0, 1.0],
                [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            )
        };
        let weighted = biquad(
            &biquad(&samples, shelf.0, shelf.1),
            high_pass.0,
            high_pass.1,
        );
        let mut sums = vec![0.0];
        for v in &weighted {
            sums.push(sums.last().unwrap() + v * v);
        }
        let window = ((rate * 0.2) as usize).min(weighted.len());
        let loudest = (0..=weighted.len() - window)
            .map(|at| (sums[at + window] - sums[at]) / window as f64)
            .fold(0.0, f64::max);
        (10.0 * loudest.log10() - 0.691, peak)
    }

    /// The sounds are set to one loudness and none passes 0.95 at the full volume: the volume of
    /// the settings is the only one, so that no sound is louder than another (#2701).
    #[test]
    fn every_sound_is_as_loud_as_the_others_and_none_clips() {
        let loud: Vec<(&str, f64, f64)> = WAVS
            .iter()
            .map(|(name, file)| {
                let (lufs, peak) = loudness(&Pcm::of(file).unwrap());
                (*name, lufs, peak)
            })
            .collect();
        let (low, high) = loud
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), (_, lufs, _)| {
                (low.min(*lufs), high.max(*lufs))
            });
        assert!(high - low <= 0.2, "{high} - {low} dB apart: {loud:?}");
        assert!((-20.5..=-19.0).contains(&low), "{low} LUFS: {loud:?}");
        for (name, _, peak) in loud {
            assert!(peak <= 0.951, "{name} peaks at {peak}");
        }
    }

    #[test]
    fn the_default_is_heard_as_the_default_of_a_kind_of_nothing_in_particular() {
        assert_eq!(wav(DEFAULT_SOUND), wav("message"));
        assert!(wav(DEFAULT_SOUND).is_some());
        assert_eq!(wav("zen"), None);
        assert_eq!(wav("foghorn"), None);
    }

    #[test]
    fn a_volume_scales_the_samples_and_never_passes_full_scale() {
        let pcm = Pcm {
            rate: 22_050,
            bytes: [1_000i16, -1_000, 30_000]
                .iter()
                .flat_map(|s| s.to_le_bytes())
                .collect(),
        };
        let half: Vec<i16> = pcm
            .at(0.5)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect();
        assert_eq!(half, [500, -500, 15_000]);
        let loud: Vec<i16> = pcm
            .at(4.0)
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect();
        assert_eq!(loud, [4_000, -4_000, i16::MAX]);
    }

    #[test]
    fn what_is_not_a_mono_16_bit_wav_is_refused() {
        assert_eq!(Pcm::of(b"not a wav file at all"), None);
        let mut stereo = wav("message").unwrap().to_vec();
        stereo[22] = 2;
        assert_eq!(Pcm::of(&stereo), None);
    }
}
