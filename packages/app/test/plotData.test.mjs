import assert from "node:assert/strict";
import { test } from "node:test";
import { barRows, columnsOf, parseTable } from "../src/plotData.ts";

test("a table from a CSV file or a spreadsheet", () => {
  assert.deepEqual(parseTable('name,sales,note\n"Smith, J","1,20,000","said ""hi"""\nLee,-3.5,\n'), {
    columns: ["name", "sales", "note"],
    rows: [["Smith, J", 120000, 'said "hi"'], ["Lee", -3.5, null]],
  });
  assert.deepEqual(parseTable("a\tb\r\n12%\t₹ 40\r\n"), { columns: ["a", "b"], rows: [[12, 40]] });
  assert.deepEqual(parseTable("a;b\n1;2").rows, [[1, 2]]);
  // Dates, codes and words stay as they are.
  assert.deepEqual(parseTable("a,b,c\n2026-01-05,1-2,3x").rows, [["2026-01-05", "1-2", "3x"]]);
  // Names must differ for a chart to tell columns apart.
  assert.deepEqual(parseTable("a,a,\n1,2,3").columns, ["a", "a 2", "Column 3"]);
});

test("JSON is taken as it is, and mistakes are explained", () => {
  assert.deepEqual(columnsOf(parseTable('[{"a":1},{"b":2}]')), ["a", "b"]);
  assert.deepEqual(columnsOf(parseTable('{"x":[1],"y":[2]}')), ["x", "y"]);
  assert.throws(() => parseTable("[{"), /not valid JSON/);
  assert.throws(() => parseTable("only names"), /at least one row/);
  assert.throws(() => parseTable("  "), /Paste/);
});

test("bars become rows on the exchange's clock", () => {
  const f = (...v) => Float64Array.from(v);
  const d = { symbol: "T", detail: "", utcOffsetSecs: 19800, time: f(0, 60, 120), open: f(1, 2, 3), high: f(1, 2, 3), low: f(1, 2, 3), close: f(1, 2, 3), volume: f(0, 0, 9) };
  const r = barRows([{ name: "T", data: d }], 2);
  assert.deepEqual(r.time, [19860, 19920]);
  assert.deepEqual(r.symbol, ["T", "T"]);
  assert.deepEqual(r.volume, [0, 9]);
});
