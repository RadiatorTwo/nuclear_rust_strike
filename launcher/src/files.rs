//! The files the launcher reads and writes: its own settings (`nstrike-launcher.cfg` beside
//! it), the port's settings (`game_files/nstrike.toml`, through the game's own `settings.rs`)
//! and backups of the saves and settings (`nstrike-backups` beside the launcher). The game must
//! be closed meanwhile: it keeps its own copy in memory and writes it back.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SETTINGS_FILE: &str = "nstrike-launcher.cfg";
/// Backups go here, next to the launcher (not into `game_files`).
pub const BACKUP_DIR: &str = "nstrike-backups";
/// The files a backup holds, relative to `game_files`: the port's settings, the gamepad's
/// bindings and the game's own save (pilots, progress, its Config menu).
pub const SAVE_FILES: [&str; 3] = ["nstrike.toml", "gamepad.toml", "NUKEPC/data/nukepc.sav"];

/// The launcher's own settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// the CD image to install from
    pub image: String,
}

impl Settings {
    /// Unknown lines are ignored.
    pub fn parse(s: &str) -> Settings {
        let mut r = Settings::default();
        for line in s.lines() {
            if let Some(("image", v)) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim_end_matches('\r'))) {
                r.image = v.to_string();
            }
        }
        r
    }

    pub fn to_text(&self) -> String {
        // a value cannot hold a line break
        format!("image={}\n", self.image.replace(['\r', '\n'], " "))
    }

    /// The settings in `dir` (the defaults when there is no file).
    pub fn load(dir: &Path) -> Settings {
        std::fs::read_to_string(dir.join(SETTINGS_FILE)).map(|s| Settings::parse(&s)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&dir.join(SETTINGS_FILE), self.to_text().as_bytes())
    }
}

/// Write through a temporary file, so `path` is whole or unchanged.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("launcher-tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn io_err(kind: std::io::ErrorKind, msg: &str) -> std::io::Error {
    std::io::Error::new(kind, msg)
}

/// Copy through a temporary file, so `to` is whole or unchanged; its folder is made.
fn copy_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_atomic(to, &std::fs::read(from)?)
}

/// A backup's name as `backup` makes it: nothing that could leave the backup folder.
pub fn valid_backup_name(name: &str) -> bool {
    name.strip_prefix("backup-").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '-'))
}

/// Copy the save files of `game` (the `game_files` folder) into a new folder of `root`
/// (`backup-<seconds>`). Fails with UnexpectedEof when there is nothing to back up.
pub fn backup(game: &Path, root: &Path) -> std::io::Result<PathBuf> {
    if !SAVE_FILES.iter().any(|f| game.join(f).is_file()) {
        return Err(io_err(std::io::ErrorKind::UnexpectedEof, "there are no saves or settings to back up"));
    }
    std::fs::create_dir_all(root)?;
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut dir = None;
    for n in 0..1000u32 {
        let p = root.join(if n == 0 { format!("backup-{secs}") } else { format!("backup-{secs}-{n}") });
        match std::fs::create_dir(&p) {
            Ok(()) => {
                dir = Some(p);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let dir = dir.ok_or_else(|| io_err(std::io::ErrorKind::Other, "cannot create a backup folder"))?;
    for name in SAVE_FILES {
        let src = game.join(name);
        if src.is_file()
            && let Err(e) = copy_atomic(&src, &dir.join(name))
        {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    }
    Ok(dir)
}

/// The backups in `root`, newest first.
pub fn list_backups(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_backup_name(n))
        .collect();
    let key = |name: &str| {
        let mut parts = name.strip_prefix("backup-").unwrap_or("").split('-');
        let seconds = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let sequence = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        (seconds, sequence)
    };
    names.sort_by_key(|name| std::cmp::Reverse(key(name)));
    names
}

/// A backup's name as the player reads it: its date and time (UTC).
pub fn backup_label(name: &str) -> String {
    let Some(secs) = name.strip_prefix("backup-").and_then(|r| r.split('-').next()).and_then(|s| s.parse::<u64>().ok()) else {
        return name.to_string();
    };
    let (days, rest) = (secs / 86400, secs % 86400);
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rest / 3600, rest / 60 % 60, rest % 60)
}

/// Put the files of backup `name` (in `root`) back into `game`. The current files are backed
/// up first, so a restore can be undone. Returns how many files were restored.
pub fn restore(root: &Path, name: &str, game: &Path) -> std::io::Result<usize> {
    if !valid_backup_name(name) {
        return Err(io_err(std::io::ErrorKind::InvalidInput, "not a backup name"));
    }
    let from = root.join(name);
    if !SAVE_FILES.iter().any(|f| from.join(f).is_file()) {
        return Err(io_err(std::io::ErrorKind::InvalidData, "the backup holds no files"));
    }
    if !game.is_dir() {
        return Err(io_err(std::io::ErrorKind::NotFound, "the game is not installed"));
    }
    match backup(game, root) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
        Err(e) => return Err(e),
    }
    let mut restored = 0;
    for f in SAVE_FILES {
        let src = from.join(f);
        if src.is_file() {
            copy_atomic(&src, &game.join(f))?;
            restored += 1;
        }
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("nstrike-launcher-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn settings_survive_a_save_and_load() {
        let dir = temp("settings");
        assert_eq!(Settings::load(&dir), Settings::default());
        let s = Settings { image: r"D:\Images\Nuclear Strike (USA).bin".into() };
        s.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), s);
        assert_eq!(Settings::parse(&Settings { image: "a\nb".into() }.to_text()).image, "a b");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backup_and_restore_round_trip() {
        let root = temp("backup");
        let (game, backups) = (root.join("game_files"), root.join("backups"));
        std::fs::create_dir_all(game.join("NUKEPC/data")).unwrap();
        assert!(backup(&game, &backups).is_err());
        std::fs::write(game.join("NUKEPC/data/nukepc.sav"), "old").unwrap();
        let first = backup(&game, &backups).unwrap();
        std::fs::write(game.join("NUKEPC/data/nukepc.sav"), "new").unwrap();
        let name = first.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(restore(&backups, &name, &game).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(game.join("NUKEPC/data/nukepc.sav")).unwrap(), "old");
        let all = list_backups(&backups);
        assert_eq!(all.len(), 2);
        let kept = all.iter().find(|n| **n != name).unwrap();
        assert_eq!(std::fs::read_to_string(backups.join(kept).join("NUKEPC/data/nukepc.sav")).unwrap(), "new");
        for bad in ["", "backup-", "../backup-1", "backup-x", "other"] {
            assert!(!valid_backup_name(bad), "{bad:?}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn backup_names_read_as_dates() {
        assert_eq!(backup_label("backup-0"), "1970-01-01 00:00:00 UTC");
        assert_eq!(backup_label("backup-1765584000-2"), "2025-12-13 00:00:00 UTC");
        assert_eq!(backup_label("other"), "other");
    }
}
