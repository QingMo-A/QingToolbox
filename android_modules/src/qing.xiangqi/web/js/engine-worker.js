/*
 * Search worker.
 *
 * One request at a time, answered by job id. The search itself is synchronous and
 * time-bounded, so a "cancel" cannot interrupt it mid-flight — the page simply ignores a
 * result whose job id is stale, and the next request queues behind this one. That is
 * acceptable because every search is capped at well under two seconds.
 */
importScripts('rules.js', 'engine.js');

self.onmessage = function (event) {
  const data = event.data || {};
  if (data.type !== 'search') return;

  const job = data.job;
  try {
    const pos = self.XiangqiRules.fromFen(data.fen);
    const result = self.XiangqiEngine.search(pos, data.options || {});
    self.postMessage({ type: 'result', job: job, ok: true, result: result });
  } catch (error) {
    self.postMessage({
      type: 'result',
      job: job,
      ok: false,
      error: String((error && error.message) || error)
    });
  }
};
