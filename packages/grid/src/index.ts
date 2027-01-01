// @speedycharts/grid: lightweight virtualized DOM data grid.
// Zero external dependencies. Keeps native text selection, Ctrl+C, clickable links,
// inline editing, accessibility, and CSS-variable dark/light theming while rendering
// only visible rows for smooth scrolling over large datasets.

import {
  displayValue,
  filterRows,
  flattenColumns,
  rawValue,
  rowsToCsv,
  sortRows,
  virtualWindow,
  type ColumnDef,
  type RowData,
  type SortDir,
  type ValueParams,
} from "./model";

export type { ColumnDef, RowData, SortDir, ValueParams };
export { displayValue, filterRows, flattenColumns, rowsToCsv, sortRows, virtualWindow };

export interface GridOptions<T extends RowData = RowData> {
  columnDefs: ColumnDef<T>[];
  rowData: T[];
  defaultColDef?: Partial<ColumnDef<T>>;
  rowHeight?: number;
  headerHeight?: number;
  pagination?: boolean;
  paginationPageSize?: number;
  paginationPageSizeSelector?: number[];
  quickFilter?: string;
  onRowClicked?: (event: { data: T; rowIndex: number; event: MouseEvent }) => void;
  onCellClicked?: (event: { data: T; colDef: ColumnDef<T>; value: unknown; rowIndex: number; event: MouseEvent }) => void;
  onCellValueChanged?: (event: { data: T; colDef: ColumnDef<T>; oldValue: unknown; newValue: unknown; rowIndex: number }) => void;
}

export interface GridApi<T extends RowData = RowData> {
  setRowData(rows: T[]): void;
  setColumnDefs(defs: ColumnDef<T>[]): void;
  setQuickFilter(query: string): void;
  getDisplayedRows(): T[];
  exportDataAsCsv(opts?: { fileName?: string }): string;
  refresh(): void;
  destroy(): void;
}

const STYLE_ID = "speedycharts-grid-style";

function ensureStyles() {
  if (typeof document === "undefined" || document.getElementById(STYLE_ID)) return;
  const s = document.createElement("style");
  s.id = STYLE_ID;
  s.textContent = `
.sc-grid{--sc-grid-bg:#0d1117;--sc-grid-head:#161b22;--sc-grid-row-alt:rgba(255,255,255,.02);--sc-grid-hover:rgba(56,189,248,.10);--sc-grid-border:#1f2937;--sc-grid-text:#e2e8f0;--sc-grid-muted:#94a3b8;--sc-grid-accent:#38bdf8;
display:flex;flex-direction:column;width:100%;height:100%;background:var(--sc-grid-bg);color:var(--sc-grid-text);border:1px solid var(--sc-grid-border);border-radius:6px;font:12px/1.35 system-ui,"Segoe UI",sans-serif;overflow:hidden;position:relative}
.sc-grid-scroll{flex:1;min-height:0;overflow:auto;position:relative}
.sc-grid-head{position:sticky;top:0;z-index:4;background:var(--sc-grid-head);border-bottom:1px solid var(--sc-grid-border);width:max-content;min-width:100%}
.sc-grid-hrow{display:flex;align-items:stretch}
.sc-grid-hcell{position:relative;box-sizing:border-box;display:flex;align-items:center;gap:4px;padding:0 8px;font-weight:600;color:var(--sc-grid-muted);border-right:1px solid var(--sc-grid-border);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;flex-shrink:0;user-select:none;background:var(--sc-grid-head)}
.sc-grid-hcell.sortable{cursor:pointer}.sc-grid-hcell.sortable:hover{color:var(--sc-grid-text)}
.sc-grid-hcell.num{justify-content:flex-end}
.sc-grid-resizer{position:absolute;top:0;right:0;width:5px;height:100%;cursor:col-resize}
.sc-grid-resizer:hover{background:var(--sc-grid-accent)}
.sc-grid-body{position:relative;width:max-content;min-width:100%}
.sc-grid-rows{position:absolute;left:0;right:0;top:0}
.sc-grid-row{display:flex;align-items:center;border-bottom:1px solid var(--sc-grid-border);background:var(--sc-grid-bg)}
.sc-grid-row:nth-child(even){background:var(--sc-grid-row-alt)}
.sc-grid-row:hover{background:var(--sc-grid-hover)}
.sc-grid-cell{box-sizing:border-box;padding:0 8px;height:100%;display:flex;align-items:center;border-right:1px solid var(--sc-grid-border);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;flex-shrink:0}
.sc-grid-cell.num{justify-content:flex-end;font-variant-numeric:tabular-nums;font-family:"JetBrains Mono",ui-monospace,monospace}
.sc-grid-cell.pinned-left{position:sticky;z-index:2;background:inherit}
.sc-grid-hcell.pinned-left{position:sticky;z-index:6}
.sc-grid-cell.pinned-right{position:sticky;z-index:2;background:inherit}
.sc-grid-hcell.pinned-right{position:sticky;z-index:6}
.sc-grid-edit{width:100%;height:calc(100% - 4px);box-sizing:border-box;background:var(--sc-grid-bg);color:var(--sc-grid-text);border:1px solid var(--sc-grid-accent);border-radius:3px;padding:0 4px;font:inherit}
.sc-grid-footer{display:flex;align-items:center;justify-content:space-between;gap:8px;padding:5px 10px;border-top:1px solid var(--sc-grid-border);background:var(--sc-grid-head);color:var(--sc-grid-muted);font-size:11px;flex-shrink:0}
.sc-grid-footer button,.sc-grid-footer select{background:var(--sc-grid-bg);color:var(--sc-grid-text);border:1px solid var(--sc-grid-border);border-radius:4px;padding:2px 7px;font:inherit;cursor:pointer}
.sc-grid-footer button:disabled{opacity:.4;cursor:default}
.sc-grid-empty{padding:24px;text-align:center;color:var(--sc-grid-muted)}`;
  document.head.appendChild(s);
}

function mergeCol<T>(def: ColumnDef<T>, base?: Partial<ColumnDef<T>>): ColumnDef<T> {
  if (!base) return { ...def };
  const merged: ColumnDef<T> = { ...base, ...def };
  if (def.children) merged.children = def.children.map((c) => mergeCol(c, base));
  return merged;
}

export function createGrid<T extends RowData = RowData>(container: HTMLElement, opts: GridOptions<T>): GridApi<T> {
  ensureStyles();
  const root = document.createElement("div");
  root.className = "sc-grid";
  root.setAttribute("role", "grid");

  const scroller = document.createElement("div");
  scroller.className = "sc-grid-scroll";
  const head = document.createElement("div");
  head.className = "sc-grid-head";
  const body = document.createElement("div");
  body.className = "sc-grid-body";
  const rowsLayer = document.createElement("div");
  rowsLayer.className = "sc-grid-rows";
  body.appendChild(rowsLayer);
  scroller.append(head, body);
  root.appendChild(scroller);

  const footer = document.createElement("div");
  footer.className = "sc-grid-footer";
  if (opts.pagination) root.appendChild(footer);
  container.appendChild(root);

  const rowHeight = opts.rowHeight ?? 32;
  const headerHeight = opts.headerHeight ?? 36;
  const widths = new Map<string, number>();
  let columnDefs = opts.columnDefs.map((c) => mergeCol(c, opts.defaultColDef));
  let flat = flattenColumns(columnDefs);
  let rawRows = opts.rowData.slice();
  let filters: Record<string, string> = {};
  let quickFilter = opts.quickFilter ?? "";
  let sortField: string | null = null;
  let sortDir: SortDir = null;
  let pageSize = opts.paginationPageSize ?? 100;
  let page = 0;
  let displayed: T[] = [];
  let pagedRows: T[] = [];
  let raf = 0;

  const colKey = (c: ColumnDef<T>, idx: number) => c.field ?? `__col_${idx}`;
  const colWidth = (c: ColumnDef<T>, idx: number) => widths.get(colKey(c, idx)) ?? c.width ?? 130;

  const pinOffsets = () => {
    const left = new Map<number, number>();
    const right = new Map<number, number>();
    let accL = 0;
    for (let i = 0; i < flat.leaves.length; i++) {
      if (flat.leaves[i]!.pinned === "left") {
        left.set(i, accL);
        accL += colWidth(flat.leaves[i]!, i);
      }
    }
    let accR = 0;
    for (let i = flat.leaves.length - 1; i >= 0; i--) {
      if (flat.leaves[i]!.pinned === "right") {
        right.set(i, accR);
        accR += colWidth(flat.leaves[i]!, i);
      }
    }
    return { left, right };
  };

  const recompute = () => {
    displayed = sortRows(filterRows(rawRows, flat.leaves, filters, quickFilter), flat.leaves, sortField, sortDir);
    if (opts.pagination) {
      const pages = Math.max(1, Math.ceil(displayed.length / pageSize));
      page = Math.min(page, pages - 1);
      pagedRows = displayed.slice(page * pageSize, (page + 1) * pageSize);
    } else {
      pagedRows = displayed;
    }
    paintHeader();
    paintRows();
    if (opts.pagination) paintFooter();
  };

  const paintHeader = () => {
    head.textContent = "";
    const { left, right } = pinOffsets();
    if (flat.hasGroups) {
      const grow = document.createElement("div");
      grow.className = "sc-grid-hrow";
      grow.style.height = "26px";
      let cursor = 0;
      for (const g of flat.groups) {
        let gw = 0;
        for (let k = 0; k < g.span; k++) gw += colWidth(flat.leaves[cursor + k]!, cursor + k);
        const cell = document.createElement("div");
        cell.className = "sc-grid-hcell";
        cell.style.width = `${gw}px`;
        cell.textContent = g.label;
        grow.appendChild(cell);
        cursor += g.span;
      }
      head.appendChild(grow);
    }
    const row = document.createElement("div");
    row.className = "sc-grid-hrow";
    row.style.height = `${headerHeight}px`;
    flat.leaves.forEach((col, i) => {
      const w = colWidth(col, i);
      const cell = document.createElement("div");
      cell.className = "sc-grid-hcell";
      if (col.sortable !== false && col.field) cell.classList.add("sortable");
      if (col.type === "numericColumn") cell.classList.add("num");
      if (left.has(i)) {
        cell.classList.add("pinned-left");
        cell.style.left = `${left.get(i)}px`;
      } else if (right.has(i)) {
        cell.classList.add("pinned-right");
        cell.style.right = `${right.get(i)}px`;
      }
      cell.style.width = `${w}px`;
      const arrow = col.field && sortField === col.field ? (sortDir === "asc" ? " ▲" : " ▼") : "";
      cell.textContent = `${col.headerName ?? col.field ?? ""}${arrow}`;
      cell.onclick = (e) => {
        if ((e.target as HTMLElement).classList.contains("sc-grid-resizer")) return;
        if (col.sortable === false || !col.field) return;
        if (sortField !== col.field) {
          sortField = col.field;
          sortDir = "asc";
        } else if (sortDir === "asc") {
          sortDir = "desc";
        } else {
          sortField = null;
          sortDir = null;
        }
        recompute();
      };
      if (col.resizable !== false) {
        const handle = document.createElement("div");
        handle.className = "sc-grid-resizer";
        handle.onpointerdown = (ev) => {
          ev.stopPropagation();
          const startX = ev.clientX;
          const startW = w;
          const minW = col.minWidth ?? 60;
          const move = (m: PointerEvent) => {
            widths.set(colKey(col, i), Math.max(minW, startW + m.clientX - startX));
            paintHeader();
            paintRows();
          };
          const up = () => {
            window.removeEventListener("pointermove", move);
            window.removeEventListener("pointerup", up);
          };
          window.addEventListener("pointermove", move);
          window.addEventListener("pointerup", up);
        };
        cell.appendChild(handle);
      }
      row.appendChild(cell);
    });
    head.appendChild(row);
  };

  const paintRows = () => {
    const { left, right } = pinOffsets();
    const vpH = scroller.clientHeight || container.clientHeight || 400;
    const win = virtualWindow(pagedRows.length, scroller.scrollTop, vpH, rowHeight);
    body.style.height = `${win.totalHeight}px`;
    rowsLayer.style.transform = `translateY(${win.offsetY}px)`;
    rowsLayer.textContent = "";

    if (!pagedRows.length) {
      const empty = document.createElement("div");
      empty.className = "sc-grid-empty";
      empty.textContent = "No rows to show";
      rowsLayer.appendChild(empty);
      return;
    }

    for (let r = win.start; r < win.end; r++) {
      const data = pagedRows[r]!;
      const rowEl = document.createElement("div");
      rowEl.className = "sc-grid-row";
      rowEl.setAttribute("role", "row");
      rowEl.style.height = `${rowHeight}px`;
      if (opts.onRowClicked) {
        rowEl.style.cursor = "pointer";
        rowEl.onclick = (event) => opts.onRowClicked?.({ data, rowIndex: r, event });
      }
      flat.leaves.forEach((col, c) => {
        const cell = document.createElement("div");
        cell.className = "sc-grid-cell";
        if (col.type === "numericColumn") cell.classList.add("num");
        if (col.cellClass) cell.classList.add(...col.cellClass.split(/\s+/).filter(Boolean));
        if (left.has(c)) {
          cell.classList.add("pinned-left");
          cell.style.left = `${left.get(c)}px`;
        } else if (right.has(c)) {
          cell.classList.add("pinned-right");
          cell.style.right = `${right.get(c)}px`;
        }
        cell.style.width = `${colWidth(col, c)}px`;
        const val = rawValue(data, col, r);
        const vp: ValueParams<T> = { data, value: val, colDef: col, rowIndex: r };
        if (col.cellRenderer) {
          const out = col.cellRenderer(vp);
          if (typeof out === "string") cell.innerHTML = out;
          else if (out) cell.appendChild(out);
        } else {
          cell.textContent = displayValue(data, col, r);
        }
        if (opts.onCellClicked) {
          cell.onclick = (event) => opts.onCellClicked?.({ data, colDef: col, value: val, rowIndex: r, event });
        }
        const canEdit = typeof col.editable === "function" ? col.editable(vp) : !!col.editable;
        if (canEdit && col.field) {
          cell.ondblclick = (ev) => {
            ev.stopPropagation();
            const inp = document.createElement("input");
            inp.className = "sc-grid-edit";
            inp.value = val === null || val === undefined ? "" : String(val);
            cell.textContent = "";
            cell.appendChild(inp);
            inp.focus();
            inp.select();
            const commit = () => {
              const oldValue = data[col.field!];
              const next: unknown = col.type === "numericColumn" && inp.value !== "" && Number.isFinite(Number(inp.value))
                ? Number(inp.value)
                : inp.value;
              (data as RowData)[col.field!] = next;
              opts.onCellValueChanged?.({ data, colDef: col, oldValue, newValue: next, rowIndex: r });
              paintRows();
            };
            inp.onblur = commit;
            inp.onkeydown = (k) => {
              if (k.key === "Enter") inp.blur();
              else if (k.key === "Escape") paintRows();
            };
          };
        }
        rowEl.appendChild(cell);
      });
      rowsLayer.appendChild(rowEl);
    }
  };

  const paintFooter = () => {
    footer.textContent = "";
    const pages = Math.max(1, Math.ceil(displayed.length / pageSize));
    const start = displayed.length ? page * pageSize + 1 : 0;
    const end = Math.min(displayed.length, (page + 1) * pageSize);
    const info = document.createElement("span");
    info.textContent = `${start.toLocaleString()}–${end.toLocaleString()} of ${displayed.length.toLocaleString()}`;

    const controls = document.createElement("div");
    controls.style.cssText = "display:flex;align-items:center;gap:6px;";
    const sizes = opts.paginationPageSizeSelector ?? [50, 100, 500, 1000];
    const sel = document.createElement("select");
    for (const sz of sizes) {
      const o = document.createElement("option");
      o.value = String(sz);
      o.textContent = `${sz}/page`;
      if (sz === pageSize) o.selected = true;
      sel.appendChild(o);
    }
    sel.onchange = () => {
      pageSize = Number(sel.value) || 100;
      page = 0;
      recompute();
    };
    const prev = document.createElement("button");
    prev.textContent = "Prev";
    prev.disabled = page <= 0;
    prev.onclick = () => {
      page = Math.max(0, page - 1);
      scroller.scrollTop = 0;
      recompute();
    };
    const next = document.createElement("button");
    next.textContent = "Next";
    next.disabled = page >= pages - 1;
    next.onclick = () => {
      page = Math.min(pages - 1, page + 1);
      scroller.scrollTop = 0;
      recompute();
    };
    controls.append(sel, prev, document.createTextNode(`${page + 1}/${pages}`), next);
    footer.append(info, controls);
  };

  const scheduleRows = () => {
    if (!raf) {
      raf = requestAnimationFrame(() => {
        raf = 0;
        paintRows();
      });
    }
  };
  scroller.addEventListener("scroll", scheduleRows, { passive: true });
  const ro = new ResizeObserver(scheduleRows);
  ro.observe(scroller);

  recompute();

  return {
    setRowData(rows) {
      rawRows = rows.slice();
      page = 0;
      recompute();
    },
    setColumnDefs(defs) {
      columnDefs = defs.map((c) => mergeCol(c, opts.defaultColDef));
      flat = flattenColumns(columnDefs);
      recompute();
    },
    setQuickFilter(query) {
      quickFilter = query;
      page = 0;
      recompute();
    },
    getDisplayedRows() {
      return displayed.slice();
    },
    exportDataAsCsv(exportOpts) {
      const csv = rowsToCsv(displayed, flat.leaves);
      if (typeof document !== "undefined") {
        const blob = new Blob([csv], { type: "text/csv;charset=utf-8" });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(blob);
        a.download = exportOpts?.fileName ?? "export.csv";
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      }
      return csv;
    },
    refresh: recompute,
    destroy() {
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
      scroller.removeEventListener("scroll", scheduleRows);
      root.remove();
    },
  };
}
