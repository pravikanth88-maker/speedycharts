// Pure data helpers for @speedycharts/grid: flattening grouped headers, sorting,
// filtering, pagination, virtual window math, and RFC 4180 CSV export.

export type RowData = Record<string, unknown>;

export interface ValueParams<T = RowData> {
  data: T;
  value: unknown;
  colDef: ColumnDef<T>;
  rowIndex: number;
}

export interface ColumnDef<T = RowData> {
  field?: string;
  headerName?: string;
  width?: number;
  minWidth?: number;
  flex?: number;
  pinned?: "left" | "right" | false;
  sortable?: boolean;
  filter?: boolean;
  resizable?: boolean;
  type?: "numericColumn" | string;
  cellClass?: string;
  editable?: boolean | ((params: ValueParams<T>) => boolean);
  valueGetter?: (params: { data: T; colDef: ColumnDef<T>; rowIndex: number }) => unknown;
  valueFormatter?: (params: ValueParams<T>) => string;
  /** Returns an HTML string or DOM node. Callers must escape untrusted data when returning HTML strings. */
  cellRenderer?: (params: ValueParams<T>) => string | Node;
  children?: ColumnDef<T>[];
}

export type SortDir = "asc" | "desc" | null;

export interface HeaderGroup {
  label: string;
  span: number;
  pinned: "left" | "right" | false;
}

/** Flatten grouped column definitions into leaf columns + top header spans. */
export function flattenColumns<T>(defs: ColumnDef<T>[]): { leaves: ColumnDef<T>[]; groups: HeaderGroup[]; hasGroups: boolean } {
  const leaves: ColumnDef<T>[] = [];
  const groups: HeaderGroup[] = [];
  let hasGroups = false;
  for (const d of defs) {
    if (d.children && d.children.length > 0) {
      hasGroups = true;
      groups.push({ label: d.headerName ?? "", span: d.children.length, pinned: d.pinned ?? false });
      for (const c of d.children) {
        leaves.push({ ...c, pinned: c.pinned ?? d.pinned });
      }
    } else {
      groups.push({ label: "", span: 1, pinned: d.pinned ?? false });
      leaves.push(d);
    }
  }
  // Keep pinned-left first, middle next, pinned-right last.
  const ordered = [
    ...leaves.filter((c) => c.pinned === "left"),
    ...leaves.filter((c) => c.pinned !== "left" && c.pinned !== "right"),
    ...leaves.filter((c) => c.pinned === "right"),
  ];
  return { leaves: ordered, groups, hasGroups };
}

export function rawValue<T extends RowData>(row: T, col: ColumnDef<T>, rowIndex: number): unknown {
  if (col.valueGetter) return col.valueGetter({ data: row, colDef: col, rowIndex });
  return col.field ? row[col.field] : undefined;
}

export function displayValue<T extends RowData>(row: T, col: ColumnDef<T>, rowIndex: number): string {
  const value = rawValue(row, col, rowIndex);
  if (col.valueFormatter) return col.valueFormatter({ data: row, value, colDef: col, rowIndex });
  if (value === null || value === undefined) return "";
  return String(value);
}

/** Filter rows by global query and/or per-column case-insensitive substring queries. */
export function filterRows<T extends RowData>(
  rows: T[],
  cols: ColumnDef<T>[],
  filters: Record<string, string>,
  quickFilter = "",
): T[] {
  const active = Object.entries(filters)
    .map(([key, q]) => [key, q.trim().toLowerCase()] as const)
    .filter(([, q]) => q.length > 0);
  const qf = quickFilter.trim().toLowerCase();
  if (!active.length && !qf) return rows.slice();
  return rows.filter((row, idx) => {
    for (const [key, q] of active) {
      const col = cols.find((c) => c.field === key);
      if (!col) continue;
      const hay = `${rawValue(row, col, idx) ?? ""} ${displayValue(row, col, idx)}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    if (qf) {
      const hit = cols.some((col) =>
        `${rawValue(row, col, idx) ?? ""} ${displayValue(row, col, idx)}`.toLowerCase().includes(qf),
      );
      if (!hit) return false;
    }
    return true;
  });
}

function cmpVal(a: unknown, b: unknown): number {
  const an = a === null || a === undefined || a === "";
  const bn = b === null || b === undefined || b === "";
  if (an && bn) return 0;
  if (an) return 1;
  if (bn) return -1;
  if (typeof a === "number" && typeof b === "number") return a - b;
  const na = Number(a);
  const nb = Number(b);
  if (Number.isFinite(na) && Number.isFinite(nb) && typeof a !== "boolean" && typeof b !== "boolean") {
    return na - nb;
  }
  return String(a).localeCompare(String(b), undefined, { numeric: true, sensitivity: "base" });
}

export function sortRows<T extends RowData>(
  rows: T[],
  cols: ColumnDef<T>[],
  sortField: string | null,
  sortDir: SortDir,
): T[] {
  if (!sortField || !sortDir) return rows;
  const col = cols.find((c) => c.field === sortField);
  if (!col) return rows;
  const mul = sortDir === "desc" ? -1 : 1;
  return rows
    .map((row, idx) => ({ row, key: rawValue(row, col, idx), idx }))
    .sort((a, b) => {
      const an = a.key === null || a.key === undefined || a.key === "";
      const bn = b.key === null || b.key === undefined || b.key === "";
      if (an && bn) return a.idx - b.idx;
      if (an) return 1;
      if (bn) return -1;
      const d = cmpVal(a.key, b.key);
      return d !== 0 ? d * mul : a.idx - b.idx;
    })
    .map((x) => x.row);
}

/** Visible row index slice `[start, end)` for virtual scrolling. */
export function virtualWindow(
  totalRows: number,
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  overscan = 6,
): { start: number; end: number; offsetY: number; totalHeight: number } {
  const rh = Math.max(16, rowHeight);
  const totalHeight = totalRows * rh;
  const first = Math.floor(Math.max(0, scrollTop) / rh);
  const visible = Math.ceil(Math.max(rh, viewportHeight) / rh);
  const start = Math.max(0, first - overscan);
  const end = Math.min(totalRows, first + visible + overscan);
  return { start, end, offsetY: start * rh, totalHeight };
}

export function csvCell(v: unknown): string {
  if (v === null || v === undefined) return "";
  const s = String(v);
  return /[",\n\r]/.test(s) ? `"${s.replaceAll('"', '""')}"` : s;
}

export function rowsToCsv<T extends RowData>(rows: T[], cols: ColumnDef<T>[]): string {
  const header = cols.map((c) => csvCell(c.headerName ?? c.field ?? "")).join(",");
  const lines = rows.map((row, idx) => cols.map((c) => csvCell(rawValue(row, c, idx))).join(","));
  return [header, ...lines].join("\r\n");
}
