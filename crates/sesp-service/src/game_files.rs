//! Plugins that belong to the game. They are read and copied from, but never changed.
use std::io;

const GAME: [&str; 7] = [
    "skyrim.esm",
    "update.esm",
    "dawnguard.esm",
    "hearthfires.esm",
    "dragonborn.esm",
    "skyrimvr.esm",
    "_resourcepack.esl",
];

/// Whether this is a plugin of the game itself or of its Creation Club content.
pub fn is_game_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    GAME.contains(&name.as_str()) || is_creation_club(&name)
}

/// Creation Club files are named like `ccBGSSSE001-Fish.esm`: an author's three letters,
/// `SSE` and a number. A patch that a user makes for one is normally an `.esp`.
fn is_creation_club(lower: &str) -> bool {
    let name = lower.as_bytes();
    (lower.ends_with(".esm") || lower.ends_with(".esl"))
        && name.len() > 15
        && name.starts_with(b"cc")
        && name[2..5].iter().all(u8::is_ascii_alphabetic)
        && &name[5..8] == b"sse"
        && name[8..11].iter().all(u8::is_ascii_digit)
        && matches!(name[11], b'-' | b'_')
}

/// Every change to a plugin and every write of one goes through this.
pub(crate) fn check_can_change(name: &str) -> io::Result<()> {
    if is_game_file(name) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{name} belongs to the game and cannot be changed. Copy the record as an override into your own plugin and change it there."
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_files_are_told_from_mods() {
        for name in [
            "Skyrim.esm",
            "UPDATE.ESM",
            "HearthFires.esm",
            "_ResourcePack.esl",
            "ccBGSSSE001-Fish.esm",
            "ccKRTSSE001_Altar.esl",
        ] {
            assert!(is_game_file(name), "{name}");
            assert!(check_can_change(name).is_err(), "{name}");
        }
        for name in [
            "Skyrim.esp",
            "Skyrim.esm.esp",
            "My Skyrim.esm",
            "unofficial skyrim special edition patch.esp",
            "ccBGSSSE001-Fish - My patch.esp",
            "ccOutfits.esl",
            "cc의상의상의상의상.esl",
            "ccbgssse.esl",
            "",
        ] {
            assert!(!is_game_file(name), "{name}");
            assert!(check_can_change(name).is_ok(), "{name}");
        }
    }
}
