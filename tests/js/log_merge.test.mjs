// The merge of older pages of several logs (static/machine-logs.js, between merge:start and
// merge:end): run with `node --test tests/js`. No page in it.
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const source = fs.readFileSync(new URL("../../static/machine-logs.js", import.meta.url), "utf8");
const part = source.slice(source.indexOf("// ---- merge:start"), source.indexOf("// ---- merge:end"));
const { mergeOlder } = new Function(`${part}; return bsLogMerge;`)();

const at = (...times) => times.map((time) => ({ at: String(time) }));
const times = (merged) => merged.shown.map((one) => `${one.from}:${one.entry.at}`);

test("a chatty log and a quiet one: the quiet one's lines under the line are kept for the next ask", () => {
  // A has more, its page reaches back to 100. B's page holds 10 to 200 and has no more.
  const state = [{ oldest: "300", more: true }, { oldest: "201", more: true }];
  const merged = mergeOlder(state, [
    { lines: at(100, 150, 250), more: true },
    { lines: at(10, 50, 99, 120, 200), more: false },
  ]);
  assert.deepEqual(times(merged), ["0:100", "1:120", "0:150", "1:200", "0:250"]);
  assert.deepEqual(merged.state[0], { oldest: "100", more: true });
  // B is not done: 10, 50 and 99 are under the line and are asked for again from 120.
  assert.deepEqual(merged.state[1], { oldest: "120", more: true });
  // The next page of both: B has no more and its lines come in, none twice.
  const again = mergeOlder(merged.state, [
    { lines: at(40, 60, 90), more: true },
    { lines: at(10, 50, 99), more: false },
  ]);
  assert.deepEqual(times(again), ["0:40", "1:50", "0:60", "0:90", "1:99"]);
  assert.deepEqual(again.state[1], { oldest: "50", more: true }, "10 is under 40: still asked for");
  assert.deepEqual(again.state[0], { oldest: "40", more: true });
  // And once A has no more, B's last line comes and B is finished.
  const last = mergeOlder(again.state, [
    { lines: at(20, 30), more: false },
    { lines: at(10), more: false },
  ]);
  assert.deepEqual(times(last), ["1:10", "0:20", "0:30"]);
  assert.deepEqual(last.state.map((one) => one.more), [false, false]);
});

test("a source's oldest never moves forward", () => {
  // At the start A reaches back to 500 and B to 10.
  const state = [{ oldest: "500", more: true }, { oldest: "10", more: true }];
  const merged = mergeOlder(state, [
    { lines: at(300, 400, 499), more: true },
    { lines: at(1, 5), more: true },
  ]);
  // The line is 300 (A's page): B's 1 and 5 are under it and wait, B stays at 10.
  assert.deepEqual(times(merged), ["0:300", "0:400", "0:499"]);
  assert.deepEqual(merged.state[1], { oldest: "10", more: true });
  assert.deepEqual(merged.state[0], { oldest: "300", more: true });
});

test("a source with nothing more and nothing under the line is finished", () => {
  const state = [{ oldest: "100", more: true }, { oldest: "50", more: true }];
  const merged = mergeOlder(state, [{ lines: at(60, 70), more: true }, { lines: [], more: true }]);
  assert.deepEqual(merged.state[1].more, false, "an empty page says nothing more, whatever it claims");
  assert.deepEqual(times(merged), ["0:60", "0:70"]);
});

test("equal times in two logs are both shown, the first source first", () => {
  const state = [{ oldest: "300", more: true }, { oldest: "300", more: true }];
  const merged = mergeOlder(state, [
    { lines: at(100, 200), more: true },
    { lines: at(100, 200), more: false },
  ]);
  assert.deepEqual(times(merged), ["0:100", "1:100", "0:200", "1:200"]);
  assert.deepEqual(merged.state[1], { oldest: "100", more: false });
});

test("a failure changes nothing for its source and holds the others back to where it stops", () => {
  const state = [{ oldest: "300", more: true }, { oldest: "250", more: true }];
  const merged = mergeOlder(state, [{ failed: true }, { lines: at(100, 200, 280), more: true }]);
  assert.equal(merged.failed, true);
  assert.deepEqual(merged.state[0], { oldest: "300", more: true }, "asked again later");
  // Nothing of B is older than A's stop, so B's lines are not put above a gap: only those from 300 up (none).
  assert.deepEqual(times(merged), []);
  assert.deepEqual(merged.state[1], { oldest: "250", more: true });
});

test("times of different lengths order by size first", () => {
  const state = [{ oldest: "1000", more: true }];
  const merged = mergeOlder(state, [{ lines: at(999, 98, 100), more: false }]);
  assert.deepEqual(times(merged), ["0:98", "0:100", "0:999"]);
});
