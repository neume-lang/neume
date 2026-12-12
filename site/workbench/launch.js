export const launchLead = 0.02;

export function nextLaunchTime(loop, mode, now) {
  if (!loop || mode === "immediate") return now;
  const { at, frames, sample_rate: rate, grid } = loop;
  const ready = Math.ceil((now + launchLead - at) * rate);
  const pass = Math.floor(ready / frames);
  const offset = ready % frames;
  const step = mode === "beat" ? grid.beat_ticks : grid.bar_ticks / (mode === "half-bar" ? 2 : 1);

  function frameAt(index) {
    const tick = index * step;
    if (tick >= grid.end_tick) return frames;
    const point = grid.tempo.findLast(point => point.tick <= tick);
    return Math.round(point.frame + (tick - point.tick) * point.frames_per_tick);
  }

  // Find the first boundary after the scheduling lead, in the current
  // pass through the buffer. Its end is also the next pass's downbeat.
  let first = 0;
  let last = Math.ceil(grid.end_tick / step);
  while (first < last) {
    const middle = first + Math.floor((last - first) / 2);
    if (frameAt(middle) < offset) first = middle + 1;
    else last = middle;
  }
  return at + (pass * frames + frameAt(first)) / rate;
}
