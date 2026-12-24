// The Patterns button: finds candlestick patterns and names them on the candles.
import type { PatternConfig } from "@speedycharts/chart";
import { usePopover } from "./Layout";

export const PATTERNS_OFF: PatternConfig = { on: false, which: "all", everyday: false };

/** Saved settings, with anything unknown at its default. */
export function parsePatterns(v: unknown): PatternConfig {
  const p = (v && typeof v === "object" ? v : {}) as Partial<PatternConfig>;
  return {
    on: p.on === true,
    which: p.which === "bullish" || p.which === "bearish" ? p.which : "all",
    everyday: p.everyday === true,
  };
}

export function PatternsButton({ value, onChange }: { value: PatternConfig; onChange: (p: PatternConfig) => void }) {
  const { open, setOpen, ref } = usePopover();
  return (
    <div className="menu-anchor split-button" ref={ref}>
      <button
        type="button"
        className={value.on ? "on" : ""}
        aria-pressed={value.on}
        title="Find candlestick patterns and name them on the chart"
        onClick={() => onChange({ ...value, on: !value.on })}
      >
        Patterns
      </button>
      <button type="button" aria-label="Which patterns" title="Which patterns" onClick={() => setOpen(!open)}>
        ▾
      </button>
      {open && (
        <div className="menu profile-menu">
          <div className="menu-heading">Name</div>
          <select aria-label="Which patterns" value={value.which} onChange={(e) => onChange({ ...value, on: true, which: e.target.value as PatternConfig["which"] })}>
            <option value="all">All patterns</option>
            <option value="bullish">Bullish ones only</option>
            <option value="bearish">Bearish ones only</option>
          </select>
          <label title="Long lines, spinning tops, short candles: they turn up every few candles">
            <input type="checkbox" checked={value.everyday} onChange={(e) => onChange({ ...value, on: true, everyday: e.target.checked })} />
            Everyday candle shapes too
          </label>
          <p className="muted small">Bullish names stand under the candles, bearish ones above, and undecided ones are amber. Point at a candle to list every pattern that ends there.</p>
        </div>
      )}
    </div>
  );
}
