// The user's settings, kept in the browser's (or the desktop window's) local storage.
import { useSyncExternalStore } from "react";
import type { RollMethod } from "./series";

export interface Prefs {
  /** Adjust exchange prices for splits, and join futures without gaps. */
  adjusted: boolean;
  rollMethod: RollMethod;
  /** Trading days before the last one on which futures roll. */
  rollDays: number;
  /** Candle colours; null: the theme's. */
  barColors: { up: string; down: string } | null;
  /** Bars a second in replay. */
  replaySpeed: number;
  /** Name put on new analyses and pictures. */
  author: string;
  /** Desktop: also keep every analysis as a file here ("": off). */
  analysisFolder: string;
}

export const DEFAULTS: Prefs = { adjusted: true, rollMethod: "ratio", rollDays: 0, barColors: null, replaySpeed: 2, author: "", analysisFolder: "" };

const KEY = "speedycharts.prefs";
const listeners = new Set<() => void>();
let current = read();

const isColor = (v: unknown): v is string => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);

/** Saved settings with anything missing or damaged replaced by its default. */
export function parsePrefs(json: string | null): Prefs {
  let p: Partial<Prefs> = {};
  try {
    const v: unknown = JSON.parse(json ?? "{}");
    if (v && typeof v === "object") p = v as Partial<Prefs>;
  } catch {
    // damaged: defaults
  }
  return {
    adjusted: typeof p.adjusted === "boolean" ? p.adjusted : DEFAULTS.adjusted,
    rollMethod: p.rollMethod === "difference" || p.rollMethod === "none" ? p.rollMethod : "ratio",
    rollDays: Number.isInteger(p.rollDays) && p.rollDays! >= 0 && p.rollDays! <= 10 ? p.rollDays! : DEFAULTS.rollDays,
    barColors: p.barColors && isColor(p.barColors.up) && isColor(p.barColors.down) ? { up: p.barColors.up, down: p.barColors.down } : null,
    replaySpeed: typeof p.replaySpeed === "number" && p.replaySpeed >= 0.5 && p.replaySpeed <= 50 ? p.replaySpeed : DEFAULTS.replaySpeed,
    author: typeof p.author === "string" ? p.author.slice(0, 100) : "",
    analysisFolder: typeof p.analysisFolder === "string" ? p.analysisFolder : "",
  };
}

function read(): Prefs {
  try {
    return parsePrefs(localStorage.getItem(KEY));
  } catch {
    return DEFAULTS;
  }
}

export function getPrefs(): Prefs {
  return current;
}

export function setPrefs(patch: Partial<Prefs>) {
  current = { ...current, ...patch };
  try {
    localStorage.setItem(KEY, JSON.stringify(current));
  } catch {
    // Not remembered; still applies now.
  }
  for (const fn of [...listeners]) fn();
}

export function usePrefs(): Prefs {
  return useSyncExternalStore(
    (fn) => {
      listeners.add(fn);
      return () => void listeners.delete(fn);
    },
    () => current,
  );
}
