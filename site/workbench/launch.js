export const launchLead = 0.02;

const barIntervals = { "8-bars": 8, "4-bars": 4, "2-bars": 2, bar: 1, "half-bar": 0.5 };
const beatDivisions = { beat: 1, "1/2-beat": 2, "1/3-beat": 3, "1/4-beat": 4, "1/6-beat": 6, "1/8-beat": 8 };

export function nextLaunch(loop, mode, now) {
  if (!loop) return { at: now, bar: 0 };
  const { at, bar, frames, sample_rate: rate, grid } = loop;
  const elapsed = Math.max(0, (now - at) * rate);
  if (mode === "immediate") {
    const pass = Math.floor(elapsed / frames);
    const offset = elapsed - pass * frames;
    const point = grid.tempo.findLast(point => point.frame <= offset);
    const tick = point.tick + (offset - point.frame) / point.frames_per_tick;
    return { at: now, bar: bar + (pass * grid.end_tick + tick) / grid.bar_ticks };
  }

  const ready = Math.ceil(elapsed + launchLead * rate);
  const pass = Math.floor(ready / frames);
  const origin = bar * grid.bar_ticks;
  const step = mode in barIntervals
    ? grid.bar_ticks * barIntervals[mode]
    : grid.beat_ticks / beatDivisions[mode];

  function frameAt(index) {
    const tick = index * step - origin;
    const repeats = Math.floor(tick / grid.end_tick);
    const offset = tick - repeats * grid.end_tick;
    const point = grid.tempo.findLast(point => point.tick <= offset);
    return repeats * frames + Math.round(point.frame + (offset - point.tick) * point.frames_per_tick);
  }

  // Search the running grid around the current pass. Its next boundary
  // may be several repeats ahead, or partway through a later repeat.
  let first = Math.floor((origin + pass * grid.end_tick) / step);
  let last = Math.ceil((origin + (pass + 1) * grid.end_tick) / step);
  while (first < last) {
    const middle = first + Math.floor((last - first) / 2);
    if (frameAt(middle) < ready) first = middle + 1;
    else last = middle;
  }
  return { at: at + frameAt(first) / rate, bar: first * step / grid.bar_ticks };
}
