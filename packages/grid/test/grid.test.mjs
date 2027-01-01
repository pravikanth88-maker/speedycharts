import assert from "node:assert/strict";
import test from "node:test";
import {
  displayValue,
  filterRows,
  flattenColumns,
  rowsToCsv,
  sortRows,
  virtualWindow,
} from "../src/model.ts";

const sample = [
  { name: "Delta", price: 42.5, group: "A" },
  { name: "Alpha", price: 100, group: "B" },
  { name: "Charlie", price: null, group: "A" },
  { name: "Bravo", price: 8.2, group: "B" },
];

const cols = [
  { field: "name", headerName: "Name", pinned: "left" },
  {
    headerName: "Market",
    children: [
      { field: "price", headerName: "Price", type: "numericColumn", valueFormatter: ({ value }) => (value == null ? "—" : `$${value}`) },
      { field: "group", headerName: "Group" },
    ],
  },
];

test("flattenColumns orders pinned columns and preserves groups", () => {
  const f = flattenColumns(cols);
  assert.equal(f.hasGroups, true);
  assert.deepEqual(f.leaves.map((c) => c.field), ["name", "price", "group"]);
  assert.equal(f.groups[1].span, 2);
});

test("sortRows sorts numbers numerically and puts nulls last", () => {
  const f = flattenColumns(cols);
  const asc = sortRows(sample, f.leaves, "price", "asc").map((r) => r.name);
  assert.deepEqual(asc, ["Bravo", "Delta", "Alpha", "Charlie"]);
  const desc = sortRows(sample, f.leaves, "price", "desc").map((r) => r.name);
  assert.deepEqual(desc, ["Alpha", "Delta", "Bravo", "Charlie"]);
});

test("filterRows supports per-column and quick filters", () => {
  const f = flattenColumns(cols);
  assert.equal(filterRows(sample, f.leaves, { group: "b" }).length, 2);
  assert.equal(filterRows(sample, f.leaves, {}, "char").length, 1);
});

test("displayValue and rowsToCsv quote properly", () => {
  const f = flattenColumns(cols);
  assert.equal(displayValue(sample[2], f.leaves[1], 2), "—");
  const csv = rowsToCsv([{ name: 'A "quoted", name', price: 10, group: "X" }], f.leaves);
  assert.equal(csv, 'Name,Price,Group\r\n"A ""quoted"", name",10,X');
});

test("virtualWindow clamps bounds for 100k rows", () => {
  const w = virtualWindow(100_000, 32 * 5000, 400, 32, 4);
  assert.equal(w.start, 4996);
  assert.equal(w.end, 5017);
  assert.equal(w.offsetY, 4996 * 32);
  assert.equal(w.totalHeight, 3_200_000);
});
