// Settings: how prices are adjusted, colours, replay speed.
import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import type { ThemeName } from "@speedycharts/chart";
import { DEFAULTS, setPrefs, usePrefs } from "./prefs";
import { Updates } from "./Updates";
import type { RollMethod } from "./series";

const THEME_COLORS = { dark: { up: "#26a69a", down: "#ef5350" }, light: { up: "#08897f", down: "#d63a36" } };

export function SettingsModal({ theme, onTheme, onClose }: { theme: ThemeName; onTheme: (t: ThemeName) => void; onClose: () => void }) {
  const p = usePrefs();
  const [folder, setFolder] = useState(p.analysisFolder);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const colors = p.barColors ?? THEME_COLORS[theme];
  return (
    <div className="modal-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="options-modal settings-modal" role="dialog" aria-label="Settings">
        <div className="opt-head">
          <strong>Settings</strong>
          <button title="Close" aria-label="Close settings" onClick={onClose}>
            ✕
          </button>
        </div>
        <fieldset>
          <legend>Look</legend>
          <label>
            Theme
            <select value={theme} onChange={(e) => onTheme(e.target.value as ThemeName)}>
              <option value="dark">Dark</option>
              <option value="light">Light</option>
            </select>
          </label>
          <label>
            Up <input type="color" value={colors.up} onChange={(e) => setPrefs({ barColors: { ...colors, up: e.target.value } })} />
          </label>
          <label>
            Down <input type="color" value={colors.down} onChange={(e) => setPrefs({ barColors: { ...colors, down: e.target.value } })} />
          </label>
          <button disabled={!p.barColors} onClick={() => setPrefs({ barColors: null })}>
            Theme colours
          </button>
        </fieldset>
        <fieldset>
          <legend>Prices</legend>
          <label>
            <input type="checkbox" checked={p.adjusted} onChange={(e) => setPrefs({ adjusted: e.target.checked })} />
            Adjusted prices
          </label>
          <p className="opt-note">
            NSE's own files hold prices as traded. With this on, jumps that match a split or bonus are removed and marked on the chart; they are found
            from the prices, so check them. Kite's prices already come adjusted.
          </p>
          <label>
            Join futures by
            <select value={p.rollMethod} disabled={!p.adjusted} onChange={(e) => setPrefs({ rollMethod: e.target.value as RollMethod })}>
              <option value="ratio">ratio (keeps % moves)</option>
              <option value="difference">difference (keeps point moves)</option>
              <option value="none">nothing (leave the gaps)</option>
            </select>
          </label>
          <label>
            Roll
            <input type="number" min={0} max={10} value={p.rollDays} onChange={(e) => setPrefs({ rollDays: Math.max(0, Math.min(10, Math.round(Number(e.target.value) || 0))) })} />
            trading days before expiry
          </label>
        </fieldset>
        <fieldset>
          <legend>Replay</legend>
          <label>
            Speed
            <input type="number" min={0.5} max={50} step={0.5} value={p.replaySpeed} onChange={(e) => setPrefs({ replaySpeed: Math.max(0.5, Math.min(50, Number(e.target.value) || 1)) })} />
            bars a second
          </label>
        </fieldset>
        {isTauri() && (
          <fieldset>
            <legend>Analyses</legend>
            <label>
              Folder
              <input type="text" value={folder} placeholder="C:\\Charts\\analyses" onChange={(e) => setFolder(e.target.value)} onBlur={() => setPrefs({ analysisFolder: folder.trim() })} />
            </label>
            <p className="opt-note">
              Optional. Every analysis is then also kept as a .fcanalysis file in this folder, and files others put there show up in the list. Use a git or
              cloud-synced folder to share analyses.
            </p>
          </fieldset>
        )}
        {isTauri() && <Updates />}
        <fieldset>
          <legend>Keyboard</legend>
          <p className="opt-note">
            Ctrl+K: every command. Type a name: symbol search. Tab to a chart, then ← → pan, ↑ ↓ zoom, Home and End jump, Shift+← → read bar by bar (also
            for screen readers). Alt+← →: next chart. Alt+W: watchlist. Alt+R: replay, then Space plays, . and , step.
          </p>
        </fieldset>
        <button onClick={() => setPrefs(DEFAULTS)}>Reset settings</button>
      </div>
    </div>
  );
}
