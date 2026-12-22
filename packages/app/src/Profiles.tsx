// "Profiles" toolbar menu: volume profiles and Market Profile.
import type { ProfileConfig } from "@speedycharts/chart";
import { usePopover } from "./Layout";

export const PROFILES_OFF: ProfileConfig = {
  edge: "off",
  days: 20,
  sessions: "off",
  group: "auto",
  valueArea: 0.7,
  periodMinutes: 30,
  initialPeriods: 2,
  naked: false,
  developing: false,
};

export const profilesOn = (p: ProfileConfig) => p.edge !== "off" || p.sessions !== "off" || p.naked || p.developing;

/** A saved config with anything missing filled in; the engine clamps the numbers. */
export function parseProfiles(v: unknown): ProfileConfig {
  if (!v || typeof v !== "object") return PROFILES_OFF;
  const out: Record<string, unknown> = { ...PROFILES_OFF };
  const allowed: Record<string, string[]> = {
    edge: ["off", "visible", "composite"],
    sessions: ["off", "volume", "market"],
    group: ["auto", "day", "week", "month"],
  };
  for (const [k, was] of Object.entries(PROFILES_OFF)) {
    const x = (v as Record<string, unknown>)[k];
    if (typeof x !== typeof was) continue;
    if (allowed[k] ? allowed[k]!.includes(x as string) : typeof x !== "number" || (Number.isFinite(x) && x > 0)) out[k] = x;
  }
  return out as unknown as ProfileConfig;
}

export function ProfilesMenu({ value, onChange }: { value: ProfileConfig; onChange: (p: ProfileConfig) => void }) {
  const { open, setOpen, ref } = usePopover();
  const set = (patch: Partial<ProfileConfig>) => onChange({ ...value, ...patch });
  const number = (label: string, v: number, min: number, max: number, apply: (n: number) => void) => (
    <label>
      {label}
      <input type="number" min={min} max={max} value={v} onChange={(e) => apply(Math.max(min, Math.min(max, Math.round(Number(e.target.value) || min))))} />
    </label>
  );
  return (
    <div className="menu-anchor" ref={ref}>
      <button type="button" className={profilesOn(value) ? "on" : ""} title="Volume profiles and Market Profile" onClick={() => setOpen(!open)}>
        Profiles ▾
      </button>
      {open && (
        <div className="menu profile-menu">
          <div className="menu-heading">At the right edge</div>
          <select aria-label="Edge profile" value={value.edge} onChange={(e) => set({ edge: e.target.value as ProfileConfig["edge"] })}>
            <option value="off">Off</option>
            <option value="visible">Volume of the visible range</option>
            <option value="composite">Volume of the last sessions</option>
          </select>
          {value.edge === "composite" && number("Sessions", value.days, 1, 5000, (days) => set({ days }))}
          <div className="menu-heading">In each session</div>
          <select aria-label="Session profile" value={value.sessions} onChange={(e) => set({ sessions: e.target.value as ProfileConfig["sessions"] })}>
            <option value="off">Off</option>
            <option value="volume">Volume profile</option>
            <option value="market">Market Profile (TPO)</option>
          </select>
          <label>
            One per
            <select value={value.group} onChange={(e) => set({ group: e.target.value as ProfileConfig["group"] })}>
              <option value="auto">what fits</option>
              <option value="day">day</option>
              <option value="week">week</option>
              <option value="month">month</option>
            </select>
          </label>
          {value.sessions === "market" && (
            <>
              {number("Period, minutes", value.periodMinutes, 1, 1440, (periodMinutes) => set({ periodMinutes }))}
              {number("Initial balance, periods", value.initialPeriods, 1, 20, (initialPeriods) => set({ initialPeriods }))}
            </>
          )}
          <div className="menu-heading">Levels</div>
          <label>
            <input type="checkbox" checked={value.naked} onChange={(e) => set({ naked: e.target.checked })} />
            Naked POCs
          </label>
          <label>
            <input type="checkbox" checked={value.developing} onChange={(e) => set({ developing: e.target.checked })} />
            Developing POC and value area
          </label>
          {number("Value area, %", Math.round(value.valueArea * 100), 5, 100, (v) => set({ valueArea: v / 100 }))}
          <p className="muted small">For a range you pick, draw a “Fixed range volume profile”.</p>
        </div>
      )}
    </div>
  );
}
