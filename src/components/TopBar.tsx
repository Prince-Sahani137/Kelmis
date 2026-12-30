import { Columns2, PanelLeft } from "lucide-react";
import { setPanel } from "../lib/panels";
import { useApp, type PageId } from "../lib/ctx";
import { PAGES, QuickSwitcher } from "./QuickSwitcher";
import { WorkspacePicker } from "./WorkspacePicker";

export function TopBar({ page }: { page: PageId }) {
  const { activeProject, providers, navigate } = useApp();
  const info = PAGES.find((p) => p.id === page);
  // newbie check: is there any AI we can actually talk to?
  const hasAI = providers.some((p) => p.enabled && (p.has_key || !p.requires_key));

  return (
    <>
      <header className="topbar">
        <div className="topbar-left">
          <button type="button" className="btn ghost sm" onClick={() => setPanel("rail")} title="Toggle sidebar (Ctrl+B)" aria-label="Toggle sidebar">
            <PanelLeft size={15} />
          </button>
          <button type="button" className="btn ghost sm" onClick={() => setPanel("nopanel")} title="Toggle list panel (Ctrl+Shift+B)" aria-label="Toggle list panel">
            <Columns2 size={15} />
          </button>
          <div className="topbar-heading">
            <div className="topbar-title">{info?.label}</div>
            <div className="topbar-hint">{info?.hint}</div>
          </div>
        </div>
        <div className="topbar-center">
          <QuickSwitcher />
        </div>
        <div className="topbar-right">
          <WorkspacePicker />
        </div>
      </header>
      {/* little nudge for first timers, dips once you're set up */}
      {page !== "settings" && !hasAI && (
        <div className="setup-tip">
          <span>No AI connected yet. Add a provider to start chatting.</span>
          <button type="button" className="btn sm primary" onClick={() => navigate("settings")}>Open Settings</button>
        </div>
      )}
      {page !== "settings" && hasAI && !activeProject && (
        <div className="setup-tip">
          <span>Pick a workspace folder (top right) so the editor, Git and agents have something to work on.</span>
        </div>
      )}
    </>
  );
}
