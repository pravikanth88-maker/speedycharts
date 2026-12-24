// Formulas on the page: checking what is typed, and bars worked out from several symbols.
// Part of the WASM module that loads on first use. Charts run formulas in their engine.

import type { BarColumns } from "./protocol";

export interface FormulaInfo {
  /** Other symbols it reads, as written. */
  symbols: string[];
  /** A name per line it draws. */
  names: string[];
  /** Whether its values are prices of the charted symbol. */
  onPrice: boolean;
}

export interface FormulaError {
  error: string;
  /** Where in the text, in characters. */
  at: number;
}

/** Bars of several symbols, to work out new ones from. */
export interface SymbolBook {
  /** A symbol's bars, or (`tail`) only its newer ones. */
  set(name: string, bars: BarColumns, tail?: boolean): void;
  /** The formula's bars, such as `"NSE:TCS" / "NIFTY 50"`. Throws an Error that says what is wrong. */
  combine(text: string): BarColumns;
  free(): void;
}

export interface FormulasApi {
  check(text: string): FormulaInfo | FormulaError;
  /** What formulas may call: name, arguments, meaning. */
  functions: Array<[string, string, string]>;
  book(): SymbolBook;
}

let api: Promise<FormulasApi> | null = null;

export function loadFormulas(): Promise<FormulasApi> {
  api ??= import("./wasm/speedycharts_plot_wasm.js").then(async (m) => {
    await m.default();
    return {
      check: (text) => JSON.parse(m.checkFormula(text)) as FormulaInfo | FormulaError,
      functions: JSON.parse(m.formulaFunctions()) as Array<[string, string, string]>,
      book: () => {
        const b = new m.SymbolBook();
        return {
          set: (name, d, tail = false) => b.set(name, tail, d.time, d.open, d.high, d.low, d.close, d.volume),
          combine: (text) => {
            const all = b.combine(text);
            const n = all.length / 5;
            const col = (i: number) => all.slice(i * n, (i + 1) * n);
            return { time: col(0), open: col(1), high: col(2), low: col(3), close: col(4), volume: new Float64Array(n) };
          },
          free: () => b.free(),
        };
      },
    };
  });
  return api;
}
