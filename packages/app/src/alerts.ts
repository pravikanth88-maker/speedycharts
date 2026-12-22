// Price alerts, per instrument, saved in localStorage. An alert fires once, when
// the chart's last price reaches its level from the side it was set on. They are
// checked whenever the chart reports its last price: about twice a second while
// a feed streams, and on every data load.

import type { DrawingAnchor } from "@speedycharts/chart";

export interface PriceAlert {
  id: number;
  price: number;
  /** The level was above the last price when the alert was set. */
  above: boolean;
  /** Drawing it was set from, for the message. */
  from: string;
  created: number;
  fired?: number;
  /** On a sloped line: two of its points. `price` is then its value when the alert was set. */
  line?: [DrawingAnchor, DrawingAnchor];
}

const keyOf = (drawKey: string) => `speedycharts.alerts.${drawKey}`;

export function loadAlerts(drawKey: string): PriceAlert[] {
  try {
    const v = JSON.parse(localStorage.getItem(keyOf(drawKey)) ?? "[]") as unknown;
    return Array.isArray(v) ? (v as PriceAlert[]).filter((a) => Number.isFinite(a?.price)) : [];
  } catch {
    return [];
  }
}

export function saveAlerts(drawKey: string, alerts: PriceAlert[]): void {
  try {
    if (alerts.length) localStorage.setItem(keyOf(drawKey), JSON.stringify(alerts));
    else localStorage.removeItem(keyOf(drawKey));
  } catch {
    // storage full or blocked: alerts last for this session only
  }
}

/** A new alert at `price`, armed in the direction of the last price. */
export function makeAlert(price: number, last: number, from: string, now = Date.now()): PriceAlert {
  return { id: now, price, above: price >= last, from, created: now };
}

/** Sent when alerts were added elsewhere; `detail` is their instrument's key. */
export const ALERTS_EVENT = "speedycharts:alerts";

/** Add an alert from outside the chart, which picks it up. */
export function addAlert(drawKey: string, price: number, last: number, from: string): void {
  askNotifyPermission();
  saveAlerts(drawKey, [...loadAlerts(drawKey), makeAlert(price, last, from)]);
  window.dispatchEvent(new CustomEvent(ALERTS_EVENT, { detail: drawKey }));
}

/** Alerts that `last` triggers now (not yet fired). `levels` has the lines' present values by id. */
export function triggered(alerts: PriceAlert[], last: number, levels: ReadonlyMap<number, number> = new Map()): PriceAlert[] {
  return alerts.filter((a) => {
    const price = a.line ? levels.get(a.id) : a.price;
    return !a.fired && price !== undefined && (a.above ? last >= price : last <= price);
  });
}

/** Value of a line at bar position `at`, from the positions and prices of two of its points. */
export function lineAt(i0: number, p0: number, i1: number, p1: number, at: number): number {
  return i0 === i1 ? p1 : p0 + ((p1 - p0) * (at - i0)) / (i1 - i0);
}

/** Show a system notification when the page may (asked for when the first alert is set). */
export function notify(title: string, body: string): void {
  if (typeof Notification === "undefined" || Notification.permission !== "granted") return;
  try {
    new Notification(title, { body });
  } catch {
    // some contexts (iframes) refuse notifications
  }
}

export function askNotifyPermission(): void {
  if (typeof Notification !== "undefined" && Notification.permission === "default") {
    void Notification.requestPermission();
  }
}
