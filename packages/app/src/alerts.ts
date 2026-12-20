// Price alerts, per instrument, saved in localStorage. An alert fires once, when
// the chart's last price reaches its level from the side it was set on. They are
// checked whenever the chart reports its last price: about twice a second while
// a feed streams, and on every data load.

export interface PriceAlert {
  id: number;
  price: number;
  /** The level was above the last price when the alert was set. */
  above: boolean;
  /** Drawing it was set from, for the message. */
  from: string;
  created: number;
  fired?: number;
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

/** Alerts that `last` triggers now (not yet fired). */
export function triggered(alerts: PriceAlert[], last: number): PriceAlert[] {
  return alerts.filter((a) => !a.fired && (a.above ? last >= a.price : last <= a.price));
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
