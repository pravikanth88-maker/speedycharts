// Data for the Charts window: pasted tables, and price bars as rows.
import type { BarData, PlotData } from "@speedycharts/chart";

type Cell = string | number | null;

/** Split delimited text, with quoted cells that may hold delimiters, quotes and new lines. */
function split(text: string, by: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  const end = () => {
    row.push(cell.trim());
    cell = "";
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quoted) {
      if (c !== '"') cell += c;
      else if (text[i + 1] === '"') (cell += '"'), i++;
      else quoted = false;
    } else if (c === '"' && !cell.trim()) {
      cell = "";
      quoted = true;
    } else if (c === by) end();
    else if (c === "\n") {
      end();
      rows.push(row);
      row = [];
    } else if (c !== "\r") cell += c;
  }
  end();
  rows.push(row);
  return rows.filter((r) => r.some((c) => c));
}

/** "1,200.5", "12%" and "₹ 40" are numbers to a person who pastes a table. */
function cellOf(s: string): Cell {
  if (!s) return null;
  const n = s.replace(/^([-+]?)[₹$€£]\s*/, "$1").replace(/\s*%$/, "").replace(/(\d),(?=\d{2,3}(\D|$))/g, "$1");
  return /^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(n) ? Number(n) : s;
}

/** A pasted table: JSON rows or columns, or text from a CSV file or spreadsheet with names in its first row. */
export function parseTable(text: string): PlotData {
  const t = text.trim();
  if (!t) throw new Error("Paste a table first");
  if (/^[[{]/.test(t)) {
    try {
      return JSON.parse(t) as PlotData;
    } catch (e) {
      throw new Error(`This is not valid JSON: ${e instanceof Error ? e.message : e}`);
    }
  }
  const first = t.slice(0, t.indexOf("\n") + 1 || undefined);
  const by = ["\t", ";", ","].reduce((a, b) => (first.split(b).length > first.split(a).length ? b : a));
  const [names, ...rows] = split(t, by);
  if (!names || !rows.length) throw new Error("The table needs a row of names and at least one row below it");
  const seen = new Map<string, number>();
  const columns = names.map((n, i) => {
    const name = n || `Column ${i + 1}`;
    const k = (seen.get(name) ?? 0) + 1;
    seen.set(name, k);
    return k > 1 ? `${name} ${k}` : name;
  });
  return { columns, rows: rows.map((r) => columns.map((_, i) => cellOf(r[i] ?? ""))) };
}

/** Column names of any form of data. */
export function columnsOf(data: PlotData): string[] {
  if (Array.isArray(data)) return [...new Set(data.slice(0, 200).flatMap((r) => Object.keys(r ?? {})))];
  if ("columns" in data && Array.isArray(data.columns) && "rows" in data) return data.columns as string[];
  return Object.keys(data);
}

/** The last bars of some symbols as columns, with times as the exchange's clock shows them. */
export function barRows(list: Array<{ name: string; data: BarData }>, last: number): Record<string, Cell[]> {
  const out: Record<string, Cell[]> = { time: [], symbol: [], open: [], high: [], low: [], close: [], volume: [] };
  for (const { name, data: d } of list) {
    for (let i = Math.max(0, d.time.length - last); i < d.time.length; i++) {
      out.time!.push(d.time[i]! + d.utcOffsetSecs);
      out.symbol!.push(name);
      for (const k of ["open", "high", "low", "close", "volume"] as const) out[k]!.push(d[k][i]!);
    }
  }
  return out;
}
