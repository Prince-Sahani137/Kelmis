import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { Check, ChevronDown, Cpu } from "lucide-react";
import type { ProviderInfo } from "../lib/api";
import { isReady } from "../lib/useModelSelection";

interface ModelPickerProps {
  providers: ProviderInfo[];
  providerId: string;
  model: string;
  onChange: (providerId: string, model: string) => void;
  direction?: "up" | "down";
  align?: "left" | "right";
  disabled?: boolean;
}

export function ModelPicker({ providers, providerId, model, onChange, direction = "up", align = "left", disabled }: ModelPickerProps) {
  const [open, setOpen] = useState(false);
  const [browseProvider, setBrowseProvider] = useState(providerId);
  const [custom, setCustom] = useState("");
  const [popStyle, setPopStyle] = useState<CSSProperties>({});
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) setBrowseProvider(providerId);
  }, [open, providerId]);

  // The popover is position: fixed so it is never clipped by narrow side panels
  // (e.g. the git AI review column). Anchor it to the trigger button and keep it
  // inside the viewport.
  const positionPopover = useCallback(() => {
    const el = rootRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const gap = 8;
    const width = Math.min(460, window.innerWidth - 16);
    const desiredLeft = align === "right" ? r.right - width : r.left;
    const left = Math.max(8, Math.min(desiredLeft, window.innerWidth - width - 8));
    const style: CSSProperties = { left, width };
    if (direction === "down") style.top = Math.min(r.bottom + gap, window.innerHeight - 120);
    else style.bottom = Math.max(gap, window.innerHeight - r.top + gap);
    setPopStyle(style);
  }, [align, direction]);

  useLayoutEffect(() => {
    if (!open) return;
    positionPopover();
    const onResize = () => positionPopover();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [open, positionPopover]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const [freeOnly, setFreeOnly] = useState(false);
  const ready = providers.filter(isReady);
  const current = ready.find((p) => p.id === providerId);
  const browsing = ready.find((p) => p.id === browseProvider) ?? ready[0];

  const choose = (pid: string, m: string) => {
    if (!m.trim()) return;
    onChange(pid, m.trim());
    setOpen(false);
  };

  return (
    <div className="model-picker" ref={rootRef}>
      <button
        type="button"
        className="model-picker-btn"
        onClick={() => setOpen((v) => !v)}
        disabled={disabled}
        aria-label="Choose provider and model"
      >
        <Cpu size={13} />
        <span className="mp-provider">{current?.name ?? "No provider"}</span>
        <span>·</span>
        <span className="truncate" style={{ maxWidth: 180 }}>{model || "Choose model"}</span>
        <ChevronDown size={13} />
      </button>
      {open && (
        <div className="model-popover" style={popStyle}>
          <div className="mp-providers">
            {ready.map((p) => (
              <button
                key={p.id}
                type="button"
                className={`mp-option ${p.id === browsing?.id ? "active" : ""}`}
                onClick={() => setBrowseProvider(p.id)}
                title={p.name}
              >
                <span className="dot" />
                <span className="truncate">{p.name}</span>
              </button>
            ))}
          </div>
          <div className="mp-models">
            {!browsing && (
              <div className="small muted" style={{ padding: "6px 8px" }}>
                Nothing set up yet. Add a provider key in Settings.
              </div>
            )}
            {browsing?.models.length === 0 && (
              <div className="small muted" style={{ padding: "6px 8px" }}>
                No models listed yet. Type a model id below or fetch models in Settings.
              </div>
            )}
            <label className="small muted">
              <input type="checkbox" checked={freeOnly} onChange={(e) => setFreeOnly(e.target.checked)} /> Free only
            </label>
            {browsing?.models.filter((m) => !freeOnly || /[-:]free$/.test(m)).map((m) => {
              const active = browsing.id === providerId && m === model;
              return (
                <button
                  key={m}
                  type="button"
                  className={`mp-option ${active ? "active" : ""}`}
                  onClick={() => choose(browsing.id, m)}
                >
                  <span className="grow truncate mono" style={{ fontSize: 12 }}>{m}</span>
                  {active && <Check size={13} />}
                </button>
              );
            })}
          </div>
          <div className="mp-custom">
            <input
              className="input sm grow mono"
              placeholder={browsing ? `Custom model id for ${browsing.name}` : "Custom model id"}
              value={custom}
              onChange={(e) => setCustom(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && browsing && custom.trim()) choose(browsing.id, custom);
              }}
            />
            <button
              type="button"
              className="btn sm primary"
              disabled={!browsing || !custom.trim()}
              onClick={() => browsing && choose(browsing.id, custom)}
            >
              Use
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
