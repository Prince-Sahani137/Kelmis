import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Plus, Send, Square, Trash2, User } from "lucide-react";
import {
  api,
  errorMessage,
  newRequestId,
  type AgentEvent,
  type AiActivity,
  type AiDelta,
  type AiDone,
  type AiError,
  type ConversationSummary,
  type Message,
} from "../lib/api";
import { useApp } from "../lib/ctx";
import { useModelSelection } from "../lib/useModelSelection";
import { relativeTime } from "../lib/format";
import { Activity } from "../components/Activity";
import { Markdown } from "../components/Markdown";
import { ModelPicker } from "../components/ModelPicker";

interface Streaming {
  requestId: string;
  conversationId: string;
  content: string;
  activity: AgentEvent[];
  providerId: string;
  model: string;
}

const SUGGESTIONS = [
  "Explain the architecture of the active workspace.",
  "Write a small Rust function that parses a unified diff.",
  "Draft a concise README section for a CLI tool.",
  "What are common security mistakes in Tauri apps?",
];

// vibe check on the first words only, so "how do I fix this?" stays in chat
function intent(text: string): "agents" | "terminal" | null {
  if (/\b(in parallel|side by side|multiple agents)\b/i.test(text)) return "terminal";
  return /^(please )?(fix|add|implement|refactor|create|build|rename|write tests)\b/i.test(text) ? "agents" : null;
}

export function ChatPage() {
  const app = useApp();
  const [conversations, setConversations] = useState<ConversationSummary[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [loadingConv, setLoadingConv] = useState(false);
  const [input, setInput] = useState("");
  const [streaming, setStreaming] = useState<Streaming | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selection, setSelection] = useModelSelection(
    app.providers,
    app.defaultProvider,
    app.defaultModel,
    "nivora.chat.model",
  );

  const streamRef = useRef<Streaming | null>(null);
  const activeIdRef = useRef<string | null>(null);
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  activeIdRef.current = activeId;
  streamRef.current = streaming;

  const refreshConversations = useCallback(async () => {
    try {
      setConversations(await api.listConversations());
    } catch (e) {
      setError(errorMessage(e));
    }
  }, []);

  const openConversation = useCallback(async (id: string) => {
    setActiveId(id);
    activeIdRef.current = id;
    setLoadingConv(true);
    setError(null);
    try {
      const detail = await api.getConversation(id);
      if (activeIdRef.current === id) setMessages(detail.messages);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setLoadingConv(false);
    }
  }, []);

  // On mount: load conversations, then reopen whichever one was last active (if it still exists).
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const list = await api.listConversations();
        if (cancelled) return;
        setConversations(list);
        const last = localStorage.getItem("nivora.chat.active");
        const target = list.find((c) => c.id === last) ?? list[0];
        if (target) void openConversation(target.id);
      } catch (e) {
        if (!cancelled) setError(errorMessage(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [openConversation]);

  useEffect(() => {
    if (activeId) localStorage.setItem("nivora.chat.active", activeId);
  }, [activeId]);

  // Stream events come in as tiny deltas keyed by request id, so a stale event from an
  // aborted request can't overwrite the new one.
  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let dead = false;
    // StrictMode unmounts before listen() resolves, so late ones hang up right away
    const keep = (off: () => void) => (dead ? off() : void unlisteners.push(off));
    (async () => {
      keep(
        await listen<AiDelta>("ai-delta", (ev) => {
          if (ev.payload.channel !== "chat") return;
          const cur = streamRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          const next = { ...cur, content: cur.content + ev.payload.delta };
          streamRef.current = next;
          setStreaming(next);
        }),
      );
      keep(
        await listen<AiActivity>("ai-activity", (ev) => {
          if (ev.payload.channel !== "chat") return;
          const cur = streamRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          const list = [...cur.activity];
          if (ev.payload.index < list.length) list[ev.payload.index] = ev.payload.event;
          else if (ev.payload.index === list.length) list.push(ev.payload.event);
          else return;
          const next = { ...cur, activity: list };
          streamRef.current = next;
          setStreaming(next);
        }),
      );
      keep(
        await listen<AiDone>("ai-done", (ev) => {
          if (ev.payload.channel !== "chat") return;
          const cur = streamRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          streamRef.current = null;
          setStreaming(null);
          const saved = ev.payload.message;
          if (saved && activeIdRef.current === cur.conversationId) {
            setMessages((prev) => (prev.some((m) => m.id === saved.id) ? prev : [...prev, saved]));
          }
          void refreshConversations();
        }),
      );
      keep(
        await listen<AiError>("ai-error", (ev) => {
          if (ev.payload.channel !== "chat") return;
          const cur = streamRef.current;
          if (!cur || cur.requestId !== ev.payload.request_id) return;
          streamRef.current = null;
          setStreaming(null);
          setError(ev.payload.error);
          void refreshConversations();
        }),
      );
    })();
    return () => {
      unlisteners.forEach((u) => u());
      dead = true;
    };
  }, [refreshConversations]);

  // Keep the newest message in view.
  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ block: "end" });
  }, [messages, streaming?.content, activeId]);

  // Auto-grow the composer.
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [input]);

  const activeStreaming = streaming && streaming.conversationId === activeId ? streaming : null;
  const isStreamingHere = !!activeStreaming;
  const anyStreaming = !!streaming;

  const newChat = () => {
    setActiveId(null);
    activeIdRef.current = null;
    setMessages([]);
    setError(null);
    localStorage.removeItem("nivora.chat.active");
    textareaRef.current?.focus();
  };

  const deleteConversation = async (id: string) => {
    try {
      await api.deleteConversation(id);
      const list = await api.listConversations();
      setConversations(list);
      if (activeIdRef.current === id) {
        if (list[0]) void openConversation(list[0].id);
        else newChat();
      }
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const send = async () => {
    const content = input.trim();
    if (!content || anyStreaming) return;
    // sounds like a job, not a question? hop to the right place. send it again to just chat
    const target = intent(content);
    if (target && sessionStorage.getItem("nivora.routed") !== content) {
      sessionStorage.setItem("nivora.routed", content);
      if (target === "agents") sessionStorage.setItem("nivora.prompt", content);
      app.toast(target === "agents" ? "Looks like a coding task, moved it to Agents. Press Start run when ready" : "Opened Agent panes for parallel work", "info");
      app.navigate(target);
      return;
    }
    if (!selection.providerId || !selection.model) {
      setError("Choose a provider and model first (or add one in Settings).");
      return;
    }
    setError(null);
    let convId = activeIdRef.current;
    try {
      if (!convId) {
        const conv = await api.createConversation(null, app.activeProject?.id ?? null);
        convId = conv.id;
        setActiveId(conv.id);
        activeIdRef.current = conv.id;
        setMessages([]);
        setConversations((prev) => [
          { ...conv, message_count: 0, last_message: "" },
          ...prev,
        ]);
      }
      const requestId = newRequestId();
      const providerId = selection.providerId;
      const model = selection.model;
      const tempUser: Message = {
        id: `temp-${requestId}`,
        conversation_id: convId,
        role: "user",
        content,
        provider_id: providerId,
        model,
        created: Date.now(),
      };
      setMessages((prev) => [...prev, tempUser]);
      setInput("");
      const next: Streaming = { requestId, conversationId: convId, content: "", activity: [], providerId, model };
      streamRef.current = next;
      setStreaming(next);
      try {
        await api.sendChat({
          request_id: requestId,
          conversation_id: convId,
          provider_id: providerId,
          model,
          content,
          project_id: app.activeProject?.id ?? null,
        });
      } catch (e) {
        // Backend rejected it before saving anything, so undo the optimistic bubble.
        if (streamRef.current?.requestId === requestId) {
          streamRef.current = null;
          setStreaming(null);
        }
        setMessages((prev) => prev.filter((m) => m.id !== tempUser.id));
        setInput(content);
        setError(errorMessage(e));
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const stop = async () => {
    if (!streaming) return;
    try {
      await api.stopGeneration(streaming.requestId);
    } catch (e) {
      app.toast(errorMessage(e), "error");
    }
  };

  const providerName = useMemo(() => {
    const map = new Map(app.providers.map((p) => [p.id, p.name]));
    return (id: string) => map.get(id) ?? id;
  }, [app.providers]);

  return (
    <div className="chat-layout">
      <aside className="chat-sidebar">
        <div className="chat-sidebar-head">
          <button type="button" className="btn primary grow" onClick={newChat}>
            <Plus size={15} /> New chat
          </button>
        </div>
        <div className="conv-list">
          {conversations.length === 0 && (
            <div className="small muted" style={{ padding: "8px 6px" }}>
              No conversations yet. Start one on the right.
            </div>
          )}
          {conversations.map((c) => (
            <div
              key={c.id}
              className={`conv-item ${c.id === activeId ? "active" : ""}`}
              onClick={() => void openConversation(c.id)}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => e.key === "Enter" && void openConversation(c.id)}
            >
              <div className="conv-main">
                <div className="conv-title">{c.title || "New chat"}</div>
                <div className="conv-meta">
                  {c.message_count} msg · {relativeTime(c.updated)}
                </div>
              </div>
              <button
                type="button"
                className="conv-del"
                title="Delete conversation"
                onClick={(e) => {
                  e.stopPropagation();
                  void deleteConversation(c.id);
                }}
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>
      </aside>

      <section className="chat-main">
        <div className="chat-messages">
          {!activeId && messages.length === 0 && (
            <div className="empty-state" style={{ margin: "auto" }}>
              <div className="brand-mark" style={{ width: 52, height: 52, fontSize: 24, borderRadius: 15 }}>N</div>
              <h3>How can I help you build today?</h3>
              <p>
                Chat with any configured model. Switch provider or model at any time — even in the middle of a
                conversation. Pinned memories are shared with the model as context.
              </p>
              <div className="row wrap" style={{ justifyContent: "center", marginTop: 8 }}>
                {SUGGESTIONS.map((s) => (
                  <button key={s} type="button" className="btn sm" onClick={() => { setInput(s); textareaRef.current?.focus(); }}>
                    {s}
                  </button>
                ))}
              </div>
            </div>
          )}

          {loadingConv && messages.length === 0 && (
            <div className="small muted" style={{ textAlign: "center", padding: 20 }}>Loading conversation…</div>
          )}

          {messages.map((m) => {
            const isUser = m.role === "user";
            return (
              <div key={m.id} className={`msg ${isUser ? "user" : "assistant"}`}>
                <div className="msg-avatar">{isUser ? <User size={15} /> : "N"}</div>
                <div className="msg-body">
                  <div className="msg-meta">
                    <strong>{isUser ? "You" : "Kelmis"}</strong>
                    {!isUser && m.model && (
                      <span className="badge">
                        {providerName(m.provider_id)} · {m.model}
                      </span>
                    )}
                    <span>{relativeTime(m.created)}</span>
                  </div>
                  {!isUser && m.activity && m.activity.length > 0 && <Activity events={m.activity} />}
                  <div className="msg-content">
                    {isUser ? m.content : <Markdown>{m.content}</Markdown>}
                  </div>
                </div>
              </div>
            );
          })}

          {activeStreaming && (
            <div className="msg assistant">
              <div className="msg-avatar">N</div>
              <div className="msg-body">
                <div className="msg-meta">
                  <strong>Kelmis</strong>
                  <span className="badge">
                    {providerName(activeStreaming.providerId)} · {activeStreaming.model}
                  </span>
                  <span>streaming…</span>
                </div>
                {activeStreaming.activity.length > 0 && <Activity events={activeStreaming.activity} live />}
                <div className="msg-content">
                  {activeStreaming.content ? (
                    <>
                      <Markdown>{activeStreaming.content}</Markdown>
                      <span className="typing-cursor" />
                    </>
                  ) : (
                    <span className="muted small">Waiting for the first token… <span className="typing-cursor" /></span>
                  )}
                </div>
              </div>
            </div>
          )}
          <div ref={messagesEndRef} />
        </div>

        <div className="chat-composer-wrap">
          {error && (
            <div className="banner error" style={{ maxWidth: 900, margin: "0 auto 8px" }}>
              <span className="grow">{error}</span>
              <button type="button" className="btn ghost sm" onClick={() => setError(null)}>Dismiss</button>
            </div>
          )}
          <div className="chat-composer">
            <textarea
              ref={textareaRef}
              placeholder={activeId ? "Continue the conversation…" : "Ask anything… (Enter to send, Shift+Enter for a new line)"}
              value={input}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void send();
                }
              }}
              rows={1}
            />
            <div className="chat-composer-foot">
              <ModelPicker
                providers={app.providers}
                providerId={selection.providerId}
                model={selection.model}
                onChange={setSelection}
                disabled={anyStreaming}
              />
              <span className="chat-hint">
                {app.activeProject ? `Workspace: ${app.activeProject.name}` : "No workspace selected"}
              </span>
              <span className="grow" />
              {isStreamingHere ? (
                <button type="button" className="btn danger" onClick={() => void stop()}>
                  <Square size={13} /> Stop
                </button>
              ) : (
                <button
                  type="button"
                  className="btn primary"
                  onClick={() => void send()}
                  disabled={!input.trim() || anyStreaming}
                >
                  <Send size={14} /> Send
                </button>
              )}
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}
