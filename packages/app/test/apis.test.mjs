import assert from "node:assert/strict";
import { test } from "node:test";
import { apiId, cleanTimeframes, defaultDays, headersText, parseHeaders, PRESETS } from "../src/apis.ts";

test("ids are safe folder names, and new", () => {
  assert.equal(apiId("Twelve Data", []), "twelve-data");
  assert.equal(apiId("  Café: v2! ", []), "cafe-v2");
  assert.equal(apiId("中文", []), "api");
  assert.equal(apiId("Mine", ["mine", "mine-2"]), "mine-3");
});

test("headers are read line by line", () => {
  const h = parseHeaders("Authorization: Token {key}\n\n X-Time: 10:30 \n");
  assert.deepEqual(h, [["Authorization", "Token {key}"], ["X-Time", "10:30"]]);
  assert.deepEqual(parseHeaders(headersText(h)), h);
  assert.throws(() => parseHeaders("{key}"), /Name: value/);
});

test("timeframes are tidied and checked", () => {
  const t = (tf) => ({ tf, name: " x ", days: Number.NaN, history: -3 });
  assert.deepEqual(cleanTimeframes([t("1D"), t(" ")]), [{ tf: "1d", name: "x", days: 0, history: 0 }]);
  assert.throws(() => cleanTimeframes([t("daily")]), /not a timeframe/);
  assert.throws(() => cleanTimeframes([t("1d"), t("1D")]), /twice/);
  assert.throws(() => cleanTimeframes([]), /at least one/);
});

test("ready-made APIs hold valid timeframes, and offer dates the API has", () => {
  for (const { api } of PRESETS) {
    assert.deepEqual(cleanTimeframes(api.timeframes), api.timeframes, api.name);
    assert.equal(apiId(api.id, []), api.id);
    for (const t of api.timeframes) {
      if (t.history) assert.ok(defaultDays(t) < t.history, `${api.name} ${t.tf}`);
      if (t.days) assert.ok(defaultDays(t) / t.days < 100, `${api.name} ${t.tf}: too many requests`);
    }
  }
});
