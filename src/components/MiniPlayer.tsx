import { useState } from "react";
import { Music2, Pause, Play, SkipBack, SkipForward, Volume2 } from "lucide-react";
import { api, errorMessage } from "../lib/api";
import { useApp } from "../lib/ctx";

export function MiniPlayer() {
  const app = useApp();
  const { music, setMusic } = app;
  const [busy, setBusy] = useState(false);
  const [showVolume, setShowVolume] = useState(false);

  const run = async (fn: () => Promise<typeof music>) => {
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

  const hasTracks = music.tracks.length > 0;
  const playing = music.playing && !music.paused;
  const title = music.current?.title ?? (hasTracks ? "Pick a track" : "No music yet");

  return (
    <div className="mini-player" title="Mini music player">
      <button
        type="button"
        className="mp-btn"
        onClick={() => app.navigate("music")}
        title="Open music player"
        style={{ background: "transparent" }}
      >
        <Music2 size={15} />
      </button>
      <div className="mp-info" onClick={() => app.navigate("music")} style={{ cursor: "pointer" }}>
        <div className="mp-title">{title}</div>
        <div className="mp-artist">{music.current?.artist || (hasTracks ? `${music.tracks.length} tracks` : "Add a folder")}</div>
      </div>
      <button
        type="button"
        className="mp-btn"
        disabled={!hasTracks || busy}
        onClick={() => void run(() => api.musicPrev())}
        title="Previous track"
      >
        <SkipBack size={14} />
      </button>
      <button
        type="button"
        className="mp-btn play"
        disabled={!hasTracks || busy}
        onClick={() => void run(() => api.musicToggle())}
        title={playing ? "Pause" : "Play"}
      >
        {playing ? <Pause size={14} /> : <Play size={14} style={{ marginLeft: 1 }} />}
      </button>
      <button
        type="button"
        className="mp-btn"
        disabled={!hasTracks || busy}
        onClick={() => void run(() => api.musicNext())}
        title="Next track"
      >
        <SkipForward size={14} />
      </button>
      <button
        type="button"
        className="mp-btn"
        onClick={() => setShowVolume((v) => !v)}
        title="Volume"
      >
        <Volume2 size={14} />
      </button>
      {showVolume && (
        <input
          className="vol-slider"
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
          title={`Volume ${music.volume}%`}
        />
      )}
    </div>
  );
}
