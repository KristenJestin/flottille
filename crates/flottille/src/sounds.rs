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
    "zen-notification",
    "zen-mention",
    "zen-receive",
    "zen-info",
    "zen-success",
    "zen-complete",
    "zen-reaction",
    "zen-warning",
    "zen-error",
    "minimal-notification",
    "minimal-mention",
    "minimal-receive",
    "minimal-info",
    "minimal-success",
    "minimal-complete",
    "minimal-reaction",
    "minimal-warning",
    "minimal-error",
    "cinematic-notification",
    "cinematic-mention",
    "cinematic-info",
    "cinematic-success",
    "cinematic-complete",
    "cinematic-reaction",
    "cinematic-warning",
    "cinematic-error",
    "kenney-notification-pop",
    "kenney-success-chime",
    "kenney-confirmation-001",
    "kenney-confirmation-002",
    "kenney-drop-002",
    "kenney-pep-sound-1",
    "kenney-pep-sound-2",
    "kenney-pep-sound-3",
    "kenney-pep-sound-4",
    "kenney-pep-sound-5",
    "kenney-question-001",
    "kenney-question-002",
    "kenney-question-003",
    "kenney-question-004",
    "kenney-select-003",
    "kenney-select-004",
    "kenney-select-005",
];

/// The WAV file of a sound of `SOUNDS`. A family is its notification, which is how one is heard
/// when it is chosen.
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
    playing: tokio::sync::Mutex<Option<pulseaudio::Client>>,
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
                    play_on_the_system(&mut client, sound, volume),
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

/// One line a sound: its name, and the volume when it is not full (`zen-mention 0.5`).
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

/// The sound server's stream: the samples sent as it asks for them, then drained. The client is
/// made when there is none.
async fn play_on_the_system(
    client: &mut Option<pulseaudio::Client>,
    sound: &str,
    volume: f32,
) -> Result<(), String> {
    use pulseaudio::{AsPlaybackSource as _, Client, protocol};

    let pcm = wav(sound)
        .and_then(Pcm::of)
        .ok_or("a sound of Flottille's is not a WAV file")?;
    let samples = pcm.at(volume);
    if client.is_none() {
        let made = crate::timings::spawn_blocking(|| Client::from_env(c"Flottille"))
            .await
            .map_err(|error| format!("no audio device: {error}"))?
            .map_err(|error| format!("no audio device: no sound server answers ({error})"))?;
        *client = Some(made);
    }
    let client = client.as_ref().ok_or("no audio device")?;
    let params = protocol::PlaybackStreamParams {
        sample_spec: protocol::SampleSpec {
            format: protocol::SampleFormat::S16Le,
            channels: 1,
            sample_rate: pcm.rate,
        },
        channel_map: protocol::ChannelMap::mono(),
        cvolume: Some(protocol::ChannelVolume::norm(1)),
        sink_name: Some(protocol::DEFAULT_SINK.to_owned()),
        ..Default::default()
    };
    let mut sent = 0;
    let source = move |buffer: &mut [u8]| -> usize {
        let count = buffer.len().min(samples.len() - sent) & !1;
        buffer[..count].copy_from_slice(&samples[sent..sent + count]);
        sent += count;
        count
    };
    let stream = client
        .create_playback_stream(params, source.as_playback_source())
        .await
        .map_err(|error| format!("no audio device: the stream cannot start ({error})"))?;
    stream
        .play_all()
        .await
        .map_err(|error| format!("no audio device: the sound cannot be played ({error})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::notification_settings::{DEFAULT_SOUND, FAMILIES, SOUNDS};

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
            assert!(seconds > 0.1 && seconds < 1.5, "{sound} lasts {seconds} s");
        }
    }

    #[test]
    fn a_family_is_heard_by_its_notification() {
        for family in FAMILIES {
            let notification = format!("{}-notification", family.name);
            assert_eq!(wav(family.name), wav(&notification), "{}", family.name);
            assert!(wav(family.name).is_some());
        }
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
        let mut stereo = wav(DEFAULT_SOUND).unwrap().to_vec();
        stereo[22] = 2;
        assert_eq!(Pcm::of(&stereo), None);
    }
}
