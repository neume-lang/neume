export const launchLead = 0.02;

const barIntervals = { "8-bars": 8, "4-bars": 4, "2-bars": 2, bar: 1, "half-bar": 0.5 };
const beatDivisions = { beat: 1, "1/2-beat": 2, "1/3-beat": 3, "1/4-beat": 4, "1/6-beat": 6, "1/8-beat": 8 };

export function barAtTime(loop, time) {
  const { at, bar, frames, sample_rate: rate, grid } = loop;
  const elapsed = Math.max(0, (time - at) * rate);
  const pass = Math.floor(elapsed / frames);
  const offset = elapsed - pass * frames;
  const point = grid.tempo.findLast(point => point.frame <= offset);
  const tick = point.tick + (offset - point.frame) / point.frames_per_tick;
  return bar + (pass * grid.end_tick + tick) / grid.bar_ticks;
}

export function formatPosition(grid, bar, mode) {
  const divisions = mode === "half-bar" ? 2 : (beatDivisions[mode] ?? 1);
  const divisionsPerBar = grid.bar_ticks / grid.beat_ticks * divisions;
  const position = bar * divisionsPerBar;
  const unit = mode ? Math.round(position) : Math.floor(position + 1e-9);
  const barNumber = Math.floor(unit / divisionsPerBar) + 1;
  const beat = Math.floor(unit % divisionsPerBar / divisions) + 1;
  const remainder = unit % divisions;
  const offset = remainder ? ` + ${remainder}/${divisions}` : "";
  return `Bar ${barNumber} · beat ${beat}${offset}`;
}

export function nextLaunch(loop, mode, now, lead = launchLead) {
  if (!loop) return { at: now, bar: 0 };
  if (mode === "immediate") return { at: now, bar: barAtTime(loop, now) };
  const { at, bar, frames, sample_rate: rate, grid } = loop;
  const elapsed = Math.max(0, (now - at) * rate);

  const ready = Math.ceil(elapsed + lead * rate);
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
