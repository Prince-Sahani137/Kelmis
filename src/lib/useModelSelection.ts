import { useCallback, useEffect, useState } from "react";
import type { ProviderInfo } from "./api";

// "set up" = switched on + has its key. keyless ones (local) need at least one model
export const isReady = (p: ProviderInfo) => p.enabled && (p.requires_key ? p.has_key : p.models.length > 0);

function pickInitial(providers: ProviderInfo[], defaultProvider: string, defaultModel: string, storageKey: string) {
  try {
    const raw = localStorage.getItem(storageKey);
    if (raw) {
      const saved = JSON.parse(raw) as { providerId?: string; model?: string };
      const p = providers.find((x) => x.id === saved.providerId && isReady(x));
      if (p && saved.model) return { providerId: p.id, model: saved.model };
    }
  } catch {
    // corrupt localStorage? just fall back to the app defaults
  }
  const preferred = providers.find((p) => p.id === defaultProvider && isReady(p)) ?? providers.find(isReady);
  const model = preferred?.id === defaultProvider && defaultModel ? defaultModel : preferred?.models[0] ?? "";
  return { providerId: preferred?.id ?? "", model };
}

/** Remembers the chosen provider/model per surface (chat, git review) and falls back to the app default. */
export function useModelSelection(
  providers: ProviderInfo[],
  defaultProvider: string,
  defaultModel: string,
  storageKey: string,
) {
  const [selection, setSelection] = useState<{ providerId: string; model: string }>(() =>
    pickInitial(providers, defaultProvider, defaultModel, storageKey),
  );

  // If the stored provider disappears or is disabled, fall back to an enabled one.
  useEffect(() => {
    const current = providers.find((p) => p.id === selection.providerId);
    if (!current || !isReady(current)) {
      const next = pickInitial(providers, defaultProvider, defaultModel, storageKey);
      // nothing set up? this clears the old pick so we don't send to a ghost
      if (next.providerId !== selection.providerId || next.model !== selection.model) {
        setSelection(next);
      }
    }
  }, [providers, defaultProvider, defaultModel, storageKey, selection.providerId, selection.model]);

  const update = useCallback(
    (providerId: string, model: string) => {
      setSelection({ providerId, model });
      try {
        localStorage.setItem(storageKey, JSON.stringify({ providerId, model }));
      } catch {
        // storage unavailable
      }
    },
    [storageKey],
  );

  return [selection, update] as const;
}
