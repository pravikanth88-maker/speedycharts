import assert from "node:assert/strict";
import { test } from "node:test";
import { replaceIndicator } from "../src/indicatorLinks";

test("an indicator follows the parameters of the one it is computed from", () => {
  const rsi = { id: 1, spec: { kind: "rsi", params: [14], colors: ["#000000"], overlay: false } };
  const avg = { id: 2, spec: { kind: "ema", params: [9], colors: ["#000000"], overlay: false, on: { kind: "rsi", params: [14], output: 0 } } };
  const other = { ...avg, id: 3, spec: { ...avg.spec, on: { kind: "rsi", params: [7], output: 0 } } };
  const next = replaceIndicator([rsi, avg, other], { ...rsi, spec: { ...rsi.spec, params: [21] } });
  assert.deepEqual(next.map((a) => a.spec.on?.params), [undefined, [21], [7]]);
});
