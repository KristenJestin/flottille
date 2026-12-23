//! `flottille done`: what was done between two dates (`docs/cli.md`, `docs/done.md`).

use flottille_core::paths::Paths;
use serde_json::Value;

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(paths: &Paths, asked: Value, json: bool) -> Result<()> {
    let done = Client::connect_or_start(paths)?.request("done.show", asked)?;
    match json {
        true => println!("{done}"),
        false => print!("{}", done["markdown"].as_str().unwrap_or_default()),
    }
    Ok(())
}
