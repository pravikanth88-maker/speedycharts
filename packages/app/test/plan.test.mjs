import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { daysTo, engineLegs, parsePlan, planPath } from "../src/plan.ts";

const doc = readFileSync(new URL("../../../docs/formats/option-plan.md", import.meta.url), "utf8");
const example = /```json\r?\n([\s\S]*?)```/.exec(doc)[1];

test("the documented example opens", () => {
  const p = parsePlan(example);
  assert.equal(p.legs.length, 2);
  const legs = engineLegs(p, Date.parse("2026-12-28T10:00:00Z"));
  assert.deepEqual([legs[0].days, legs[0].iv, legs[0].qty], [1, 0.142, -75]);
  assert.equal(daysTo("2026-12-01", Date.parse("2026-12-28T10:00:00Z")), 0);
});

test("files that are not plans are refused with a reason", () => {
  const change = (f) => {
    const p = JSON.parse(example);
    f(p);
    return JSON.stringify(p);
  };
  assert.throws(() => parsePlan("{"), /not JSON/);
  assert.throws(() => parsePlan("{}"), /not a SpeedyCharts/);
  assert.throws(() => parsePlan(change((p) => (p.version = 2))), /newer/);
  assert.throws(() => parsePlan(change((p) => (p.legs[1].strike = null))), /Leg 2/);
  assert.throws(() => parsePlan(change((p) => (p.legs[0].expiry = "2026-13-45"))), /Leg 1/);
});

test("the path runs from entry to the first expiry", () => {
  const day = (s) => Date.parse(`${s}T00:00:00Z`) / 1000;
  const time = Float64Array.from(["2026-11-30", "2026-12-01", "2026-12-29", "2026-12-30"].map(day));
  const { days, prices } = planPath(parsePlan(example), time, Float64Array.of(1, 2, 3, 4), true);
  // The 1 December close (10:00 UTC) is after the 09:45 entry.
  assert.deepEqual([...prices], [2, 3]);
  assert.ok(days[0] > 0 && days[0] < 0.02);
});
