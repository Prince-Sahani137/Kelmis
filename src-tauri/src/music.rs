use crate::db::{Database, MusicTrack};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use walkdir::WalkDir;

pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav", "aiff", "aif", "wma"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicState {
    pub tracks: Vec<MusicTrack>,
    pub current_index: i64,
    pub playing: bool,
    pub paused: bool,
    pub volume: u8,
    pub backend: String,
    pub current: Option<MusicTrack>,
}

pub fn is_audio_file(file_name: &str) -> bool {
    let ext = file_name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    AUDIO_EXTENSIONS.contains(&ext.as_str())
}

/// Title/artist from "Artist - Title.ext", or the file name when there is no separator.
pub fn track_from_file(path: &Path) -> (String, String) {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name).trim().to_string();
    if let Some((artist, title)) = stem.split_once(" - ") {
        let artist = artist.trim().to_string();
        let title = title.trim().to_string();
        (if title.is_empty() { stem.clone() } else { title }, artist)
    } else {
        (if stem.is_empty() { name } else { stem }, String::new())
    }
}

/// Recursively lists audio files under [root] (depth <= 4, hidden folders skipped, deterministic order).
pub fn scan_music_folder(root: &Path, limit: usize) -> Vec<(PathBuf, String, String)> {
    if !root.is_dir() {
        return vec![];
    }
    let base = match root.canonicalize() {
        Ok(b) => b,
        Err(_) => return vec![],
    };
    let mut found: Vec<(PathBuf, String, String)> = Vec::new();
    for entry in WalkDir::new(&base).max_depth(4).follow_links(false).into_iter().filter_entry(|e| {
        e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
    }).flatten() {
        if found.len() >= limit {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_audio_file(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) {
            continue;
        }
        let (title, artist) = track_from_file(path);
        found.push((path.to_path_buf(), title, artist));
    }
    found.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
    found.truncate(limit);
    found
}

/// Wraps around a playlist; returns -1 for an empty list.
pub fn step_track_index(current: i64, size: usize, delta: i64) -> i64 {
    if size == 0 {
        return -1;
    }
    let size_i = size as i64;
    let start = if current >= 0 && current < size_i { current } else { 0 };
    ((start + delta) % size_i + size_i) % size_i
}

fn find_player() -> Option<(String, PathBuf)> {
    for name in ["mpv", "ffplay"] {
        if let Ok(path) = which::which(name) {
            return Some((name.to_string(), path));
        }
    }
    None
}

fn spawn_player(path: &Path, volume: u8) -> Result<(Child, String), String> {
    let (backend, exe) = find_player().ok_or_else(|| "No audio player found. Install mpv or ffplay (ffmpeg) to play music.".to_string())?;
    let mut cmd = Command::new(&exe);
    // mpv first (it just works), ffplay as the fallback. --no-video so it never opens a window for album art.
    if backend == "mpv" {
        cmd.arg("--no-video").arg("--really-quiet").arg("--no-terminal").arg(format!("--volume={volume}")).arg(path);
    } else {
        cmd.arg("-nodisp").arg("-autoexit").arg("-loglevel").arg("quiet").arg("-volume").arg(volume.to_string()).arg(path);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        // New session so the player has its own process group, plus PDEATHSIG so it can't outlive Nivora.
        cmd.pre_exec(|| {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| format!("Could not start {backend}: {e}"))?;
    Ok((child, backend))
}

fn signal_child(child: &Child, sig: i32) {
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(child.id()).ok().filter(|v| *v > 0) {
        unsafe {
            // The player is a session leader (setsid), so its pid is also its process group id.
            libc::kill(-pid, sig);
        }
    }
    #[cfg(not(unix))]
    let _ = (child, sig);
}

// SIGTERM first, then SIGKILL if it's still being dramatic after ~0.5s.
fn kill_child(mut child: Child) {
    signal_child(&child, libc::SIGTERM);
    for _ in 0..20 {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct Inner {
    child: Option<Child>,
    current_index: i64,
    paused: bool,
    volume: u8,
    backend: String,
    auto_advance: bool,
}

pub struct MusicPlayer {
    inner: Mutex<Inner>,
}

impl MusicPlayer {
    pub fn new(db: &Database) -> Self {
        let index = db.get_setting("music_index").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let volume = db.get_setting("music_volume").and_then(|s| s.parse::<u8>().ok()).unwrap_or(70).min(100);
        let backend = find_player().map(|(b, _)| b).unwrap_or_default();
        Self { inner: Mutex::new(Inner { child: None, current_index: index, paused: false, volume, backend, auto_advance: false }) }
    }

    fn snapshot(&self, db: &Database) -> MusicState {
        let inner = self.inner.lock().unwrap();
        let tracks = db.list_music_tracks();
        let size = tracks.len() as i64;
        // The saved index can go stale when tracks get removed; clamp it instead of indexing out of bounds.
        let current_index = if size == 0 { 0 } else if inner.current_index >= 0 && inner.current_index < size { inner.current_index } else { 0 };
        let current = tracks.get(current_index as usize).cloned();
        MusicState {
            tracks,
            current_index,
            playing: inner.child.is_some(),
            paused: inner.paused,
            volume: inner.volume,
            backend: inner.backend.clone(),
            current,
        }
    }

    pub fn state(&self, db: &Database) -> MusicState {
        self.snapshot(db)
    }

    pub fn play_index(&self, db: &Database, index: i64) -> Result<MusicState, String> {
        let tracks = db.list_music_tracks();
        if tracks.is_empty() {
            return Err("Add some music first.".into());
        }
        let size = tracks.len() as i64;
        let idx = ((index % size) + size) % size;
        let track = tracks[idx as usize].clone();
        let volume = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(child) = inner.child.take() {
                kill_child(child);
            }
            inner.paused = false;
            inner.volume
        };
        match spawn_player(Path::new(&track.path), volume) {
            Ok((child, backend)) => {
                let mut inner = self.inner.lock().unwrap();
                inner.child = Some(child);
                inner.current_index = idx;
                inner.paused = false;
                inner.backend = backend;
                inner.auto_advance = true;
                drop(inner);
                db.set_setting("music_index", &idx.to_string());
                Ok(self.snapshot(db))
            }
            Err(e) => {
                let mut inner = self.inner.lock().unwrap();
                inner.child = None;
                inner.paused = false;
                inner.auto_advance = false;
                Err(e)
            }
        }
    }

    pub fn toggle(&self, db: &Database) -> Result<MusicState, String> {
        let existing = {
            let mut inner = self.inner.lock().unwrap();
            let paused = inner.paused;
            let mut outcome: Option<()> = None;
            let mut finished = false;
            if let Some(child) = inner.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => finished = true,
                    _ => {
                        // Pause/resume with SIGSTOP/SIGCONT instead of restarting the process, so we keep the playback position.
                        if paused {
                            signal_child(child, libc::SIGCONT);
                        } else {
                            signal_child(child, libc::SIGSTOP);
                        }
                        outcome = Some(());
                    }
                }
            }
            if finished {
                inner.child = None;
                inner.paused = false;
            } else if outcome.is_some() {
                inner.paused = !paused;
            }
            outcome
        };
        if existing.is_some() {
            return Ok(self.snapshot(db));
        }
        let tracks = db.list_music_tracks();
        if tracks.is_empty() {
            return Err("Add some music first.".into());
        }
        let idx = {
            let inner = self.inner.lock().unwrap();
            if inner.current_index >= 0 && (inner.current_index as usize) < tracks.len() { inner.current_index } else { 0 }
        };
        self.play_index(db, idx)
    }

    pub fn stop(&self, db: &Database) -> MusicState {
        {
            let mut inner = self.inner.lock().unwrap();
            if let Some(child) = inner.child.take() {
                kill_child(child);
            }
            inner.paused = false;
            inner.auto_advance = false;
        }
        self.snapshot(db)
    }

    pub fn next(&self, db: &Database, delta: i64) -> Result<MusicState, String> {
        let tracks = db.list_music_tracks();
        if tracks.is_empty() {
            return Err("Add some music first.".into());
        }
        let current = self.inner.lock().unwrap().current_index;
        let next = step_track_index(current, tracks.len(), delta);
        self.play_index(db, next)
    }

    /// Called every ~1.5s by the frontend. If the player process has exited, the track finished on its own,
    /// so roll on to the next one.
    pub fn poll(&self, db: &Database) -> MusicState {
        let ended = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(child) = inner.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        inner.child = None;
                        inner.paused = false;
                        inner.auto_advance
                    }
                    _ => false,
                }
            } else {
                false
            }
        };
        if ended {
            let tracks = db.list_music_tracks();
            if !tracks.is_empty() {
                let current = self.inner.lock().unwrap().current_index;
                let next = step_track_index(current, tracks.len(), 1);
                if self.play_index(db, next).is_ok() {
                    return self.snapshot(db);
                }
            }
        }
        self.snapshot(db)
    }

    pub fn set_volume(&self, db: &Database, volume: u8) -> MusicState {
        let v = volume.min(100);
        {
            let mut inner = self.inner.lock().unwrap();
            inner.volume = v;
        }
        db.set_setting("music_volume", &v.to_string());
        self.snapshot(db)
    }

    pub fn on_tracks_changed(&self, db: &Database) {
        let tracks = db.list_music_tracks();
        let mut inner = self.inner.lock().unwrap();
        if tracks.is_empty() {
            if let Some(child) = inner.child.take() {
                kill_child(child);
            }
            inner.current_index = 0;
            inner.paused = false;
            inner.auto_advance = false;
        } else if inner.current_index < 0 || inner.current_index as usize >= tracks.len() {
            inner.current_index = 0;
        }
        let idx = inner.current_index;
        drop(inner);
        db.set_setting("music_index", &idx.to_string());
    }
}

impl Drop for MusicPlayer {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(child) = inner.child.take() {
                kill_child(child);
            }
        }
    }
}

pub fn add_music_files(db: &Database, paths: &[String]) -> Result<usize, String> {
    let mut added = 0usize;
    for raw in paths {
        let path = PathBuf::from(raw.trim());
        if !path.is_file() || !is_audio_file(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) {
            continue;
        }
        let canon = path.canonicalize().map_err(|e| format!("Could not resolve {}: {e}", path.display()))?;
        let (title, artist) = track_from_file(&canon);
        db.add_music_track(&canon.to_string_lossy(), &title, &artist);
        added += 1;
    }
    Ok(added)
}

pub fn add_music_folder(db: &Database, folder: &str) -> Result<usize, String> {
    let path = PathBuf::from(folder.trim());
    if !path.is_dir() {
        return Err("Choose an existing music folder.".into());
    }
    let tracks = scan_music_folder(&path, 500);
    let mut added = 0usize;
    for (p, title, artist) in tracks {
        db.add_music_track(&p.to_string_lossy(), &title, &artist);
        added += 1;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_artist_and_title() {
        let (title, artist) = track_from_file(Path::new("/music/Artist Name - Song Title.mp3"));
        assert_eq!(artist, "Artist Name");
        assert_eq!(title, "Song Title");
        let (title, artist) = track_from_file(Path::new("/music/Lofi Beat.ogg"));
        assert_eq!(artist, "");
        assert_eq!(title, "Lofi Beat");
    }

    #[test]
    fn detects_audio_extensions() {
        assert!(is_audio_file("song.mp3"));
        assert!(is_audio_file("SONG.FLAC"));
        assert!(!is_audio_file("cover.png"));
        assert!(!is_audio_file("notes.txt"));
    }

    #[test]
    fn scans_nested_folders_skipping_hidden_and_non_audio() {
        let dir = std::env::temp_dir().join(format!("nivora-music-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("album")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        fs::write(dir.join("B - Second.mp3"), "x").unwrap();
        fs::write(dir.join("album/A - First.flac"), "x").unwrap();
        fs::write(dir.join("album/readme.txt"), "x").unwrap();
        fs::write(dir.join(".hidden/secret.mp3"), "x").unwrap();
        let tracks = scan_music_folder(&dir, 500);
        assert_eq!(tracks.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), vec!["First", "Second"]);
        assert_eq!(tracks[0].2, "A");
        assert_eq!(scan_music_folder(&dir, 1).len(), 1);
        assert!(scan_music_folder(&dir.join("missing"), 10).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn playlist_navigation_wraps() {
        assert_eq!(step_track_index(0, 0, 1), -1);
        assert_eq!(step_track_index(0, 3, 1), 1);
        assert_eq!(step_track_index(2, 3, 1), 0);
        assert_eq!(step_track_index(0, 3, -1), 2);
        assert_eq!(step_track_index(-1, 3, 1), 1);
    }

    #[test]
    fn adds_tracks_and_handles_empty_player() {
        let db = Database::open_in_memory().unwrap();
        let player = MusicPlayer::new(&db);
        assert!(player.toggle(&db).is_err());
        assert!(player.next(&db, 1).is_err());
        let dir = std::env::temp_dir().join(format!("nivora-music-db-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("A - One.mp3"), "x").unwrap();
        fs::write(dir.join("bad.txt"), "x").unwrap();
        let added = add_music_folder(&db, &dir.to_string_lossy()).unwrap();
        assert_eq!(added, 1);
        let state = player.state(&db);
        assert_eq!(state.tracks.len(), 1);
        assert_eq!(state.current.as_ref().unwrap().title, "One");
        assert!(!state.playing);
        let state = player.set_volume(&db, 150);
        assert_eq!(state.volume, 100);
        let _ = fs::remove_dir_all(&dir);
    }
}
