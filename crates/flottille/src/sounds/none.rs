//! A system whose sounds Flottille does not play yet (macOS): none is heard, and it is said.

/// What a sound server's client is where there is one.
pub enum Client {}

pub async fn play(_: &mut Option<Client>, _: &str, _: f32) -> Result<(), String> {
    Err("Flottille plays no sound on this system yet".to_owned())
}
