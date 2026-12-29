import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FolderPlus,
  ListMusic,
  Music2,
  Pause,
  Play,
  Plus,
  SkipBack,
  SkipForward,
  Square,
  Trash2,
  Volume2,
} from "lucide-react";
import { api, errorMessage, type MusicState } from "../lib/api";
import { useApp } from "../lib/ctx";
import { Modal } from "../components/Modal";

const AUDIO_EXTENSIONS = ["mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav", "aiff", "aif", "wma"];

export function MusicPage() {
  const app = useApp();
  const { music, setMusic } = app;
  const [busy, setBusy] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);

  const run = async (fn: () => Promise<MusicState>) => {
    if (busy) return;
    setBusy(true);
    try {
      setMusic(await fn());
    } catch (e) {
      app.toast(errorMessage(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const addFiles = async () => {
    try {
      const picked = await open({
        multiple: true,
        title: "Add music files",
        filters: [{ name: "Audio", extensions: AUDIO_EXTENSIONS }],
      });
      if (!picked) return;
      const paths = Array.isArray(picked) ? picked : [picked];
      if (paths.length === 0) return;
      await run(async () => {
        const state = await api.musicAddFiles(paths);
        app.toast(`Added ${paths.length} file${paths.length === 1 ? "" : "s"}`, "success");
        return state;
      });
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const addFolder = async () => {
    try {
      const picked = await open({ directory: true, multiple: false, title: "Add a music folder" });
      if (typeof picked !== "string") return;
      await run(async () => {
        const state = await api.musicAddFolder(picked);
        app.toast(`Playlist now has ${state.tracks.length} tracks`, "success");
        return state;
      });
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const playing = music.playing && !music.paused;
  const hasTracks = music.tracks.length > 0;
  const current = music.current;

  return (
    <div className="page">
      <div className="page-header">
        <div>
          <h1>Music</h1>
          <p>A tiny one-tap player for your local library. Uses mpv or ffplay in the background — no account, no streaming.</p>
        </div>
        <div className="row wrap">
          <button type="button" className="btn" onClick={() => void addFiles()} disabled={busy}>
            <Plus size={14} /> Add files
          </button>
          <button type="button" className="btn" onClick={() => void addFolder()} disabled={busy}>
            <FolderPlus size={14} /> Add folder
          </button>
          <button type="button" className="btn danger" onClick={() => setConfirmClear(true)} disabled={busy || !hasTracks}>
            <Trash2 size={14} /> Clear
          </button>
        </div>
      </div>

      <div className="music-layout">
        <div className="playlist">
          <div className="playlist-head">
            <ListMusic size={15} style={{ color: "var(--accent-2)" }} />
            <strong className="grow">Playlist</strong>
            <span className="small muted">{music.tracks.length} tracks</span>
          </div>
          <div className="playlist-body">
            {!hasTracks && (
              <div className="empty-state" style={{ padding: 40 }}>
                <Music2 size={32} style={{ color: "var(--accent)" }} />
                <h3>Your playlist is empty</h3>
                <p>Add a folder (scanned up to 4 levels deep) or pick individual audio files.</p>
                <div className="row">
                  <button type="button" className="btn primary sm" onClick={() => void addFolder()}>
                    <FolderPlus size={13} /> Add folder
                  </button>
                  <button type="button" className="btn sm" onClick={() => void addFiles()}>
                    <Plus size={13} /> Add files
                  </button>
                </div>
              </div>
            )}
            {music.tracks.map((t, i) => {
              const isCurrent = current?.path === t.path;
              return (
                <div
                  key={t.path}
                  className={`track-row ${isCurrent ? "current" : ""}`}
                  onClick={() => void run(() => api.musicPlay(i))}
                  title={t.path}
                >
                  <span className="tr-num">{isCurrent && playing ? "▶" : i + 1}</span>
                  <div className="tr-main">
                    <div className="tr-title">{t.title}</div>
                    <div className="tr-artist">{t.artist || "Unknown artist"}</div>
                  </div>
                  <button
                    type="button"
                    className="btn ghost icon sm"
                    title="Remove from playlist"
                    onClick={(e) => {
                      e.stopPropagation();
                      void run(() => api.musicRemoveTrack(t.path));
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              );
            })}
          </div>
        </div>

        <div className="music-now">
          <div className="music-art">
            <Music2 size={72} strokeWidth={1.2} />
          </div>
          <div>
            <div className="music-now-title">{current?.title ?? "Nothing playing"}</div>
            <div className="music-now-artist">{current?.artist || (hasTracks ? "Pick a track from the playlist" : "Add music to get started")}</div>
          </div>
          <div className="music-controls">
            <button
              type="button"
              className="mc-side"
              disabled={!hasTracks || busy}
              onClick={() => void run(() => api.musicPrev())}
              title="Previous"
            >
              <SkipBack size={17} />
            </button>
            <button
              type="button"
              className="mc-big"
              disabled={!hasTracks || busy}
              onClick={() => void run(() => api.musicToggle())}
              title={playing ? "Pause" : "Play"}
            >
              {playing ? <Pause size={22} /> : <Play size={22} style={{ marginLeft: 3 }} />}
            </button>
            <button
              type="button"
              className="mc-side"
              disabled={!hasTracks || busy}
              onClick={() => void run(() => api.musicNext())}
              title="Next"
            >
              <SkipForward size={17} />
            </button>
            <button
              type="button"
              className="mc-side"
              disabled={!music.playing || busy}
              onClick={() => void run(() => api.musicStop())}
              title="Stop"
            >
              <Square size={14} />
            </button>
          </div>
          <div className="row">
            <Volume2 size={15} style={{ color: "var(--muted)" }} />
            <input
              className="vol-slider grow"
              style={{ width: "auto" }}
              type="range"
              min={0}
              max={100}
              value={music.volume}
              onChange={(e) => {
                const v = Number(e.target.value);
                setMusic({ ...music, volume: v });
              }}
              onMouseUp={(e) => void run(() => api.musicSetVolume(Number((e.target as HTMLInputElement).value)))}
              onKeyUp={(e) => void run(() => api.musicSetVolume(Number((e.target as HTMLInputElement).value)))}
            />
            <span className="small muted" style={{ width: 34, textAlign: "right" }}>{music.volume}%</span>
          </div>
          <div className="row small muted">
            <span>Backend:</span>
            {music.backend ? (
              <span className="badge green">{music.backend}</span>
            ) : (
              <span className="badge red">none found</span>
            )}
            {!music.backend && <span>Install mpv or ffmpeg (ffplay) to play audio.</span>}
          </div>
          <div className="small muted">
            Playback runs as a separate process; pausing sends SIGSTOP and resuming sends SIGCONT. The current track
            advances automatically when it ends.
          </div>
        </div>
      </div>

      {confirmClear && (
        <Modal
          title="Clear playlist?"
          onClose={() => setConfirmClear(false)}
          footer={
            <>
              <button type="button" className="btn" onClick={() => setConfirmClear(false)}>Cancel</button>
              <button
                type="button"
                className="btn danger"
                onClick={() => {
                  setConfirmClear(false);
                  void run(() => api.musicClear());
                }}
              >
                <Trash2 size={14} /> Clear playlist
              </button>
            </>
          }
        >
          <p className="small" style={{ margin: 0, color: "var(--text-soft)" }}>
            This removes all {music.tracks.length} tracks from the Kelmis playlist and stops playback. Your audio files
            are not deleted.
          </p>
        </Modal>
      )}
    </div>
  );
}
