import assert from "node:assert/strict";
import { test } from "node:test";
import { OrderBook, withoutStreamed } from "../../chart/src/flow";
import { barsOf, decodeFlow, FLOW_OFF, flowOn, parseFlow, parseRule } from "../src/orderflow";

const agg = (a, f, l, q, m = false) => ({ a, f, l, q: String(q), p: "100", T: 1000 + a, m });

test("fetched trades leave out what was streamed", () => {
  // The order with trades 8 to 12 was under way when the stream began at 11.
  const t = withoutStreamed([agg(1, 5, 7, 3, true), agg(2, 8, 12, 5), agg(3, 13, 13, 9)], 11, new Map([[11, 1], [12, 1.5], [13, 9]]));
  assert.deepEqual(t.size, [3, 2.5]);
  assert.deepEqual(t.buy, [0, 1]);
});

const upd = (U, u, b = [], a = []) => ({ U, u, b, a });

test("the order book follows a snapshot and starts over after a miss", () => {
  const k = new OrderBook();
  assert.ok(k.update(upd(9, 10, [["99", "7"]])));
  assert.ok(k.update(upd(11, 12, [["99", "2"]], [["101", "0"]])));
  // Older than the first update waiting: refused.
  assert.equal(k.snapshot({ lastUpdateId: 5, bids: [], asks: [] }), false);
  assert.ok(k.snapshot({ lastUpdateId: 10, bids: [["98", "1"], ["99", "1"]], asks: [["101", "4"], ["102", "5"]] }));
  const top = k.top(5);
  assert.deepEqual([...top.bidPrice], [99, 98]);
  assert.deepEqual([...top.bidSize], [2, 1]);
  assert.deepEqual([...top.askPrice], [102]);
  assert.ok(k.update(upd(13, 13, [["98", "0"]])));
  assert.deepEqual([...k.top(1).bidPrice], [99]);
  assert.equal(k.update(upd(20, 21)), false);
  assert.equal(k.ready, false);
});

test("a recording is decoded and made into bars", () => {
  const v = [3, 3, 1, 1, 0, 900, 1000, 10, 12, 11, 1, 2, 3, 1, 0, 1, 500, 500, 700, 1, 0, 1, 9, 13, 9.5, 4, 5, 6, 2000, 5000];
  const f = decodeFlow(Float64Array.from(v).buffer);
  assert.equal(f.estimated, true);
  assert.deepEqual([...f.trades.price], [10, 12, 11]);
  assert.equal(f.books.length, 2);
  assert.deepEqual([[...f.books[0].bidPrice], [...f.books[0].askSize], f.books[1].time], [[9], [5], 700]);
  assert.deepEqual(f.gaps, [[2000, 5000]]);
  const b = barsOf(f.trades, 1000);
  assert.deepEqual([[...b.time], [...b.high], [...b.close], [...b.volume]], [[0, 1], [12, 11], [12, 11], [3, 3]]);
});

test("settings and bar rules are checked", () => {
  assert.deepEqual(parseFlow({ footprint: "nonsense", ratio: "4", delta: true }), { ...FLOW_OFF, delta: true });
  assert.ok(!flowOn(FLOW_OFF) && flowOn({ ...FLOW_OFF, big: -1 }));
  assert.deepEqual(parseRule("delta:50"), { kind: "delta", size: 50 });
  for (const bad of ["", "1m", "delta:0", "delta:x", "time:5", "delta:5:1"]) assert.equal(parseRule(bad), null);
});
