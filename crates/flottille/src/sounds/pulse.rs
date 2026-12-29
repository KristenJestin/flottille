//! The sound server of a Linux session.

pub use pulseaudio::Client;
use pulseaudio::{AsPlaybackSource as _, protocol};

use super::{Pcm, wav};

/// The sound server's stream: the samples sent as it asks for them, then drained. The client is
/// made when there is none.
pub async fn play(client: &mut Option<Client>, sound: &str, volume: f32) -> Result<(), String> {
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
