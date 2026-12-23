import { nextLaunch } from "./launch.js";

// The scheduled source gates this processor on the same sample grid as a
// stereo preview. A silent input before launch leaves every delay line idle.
class LiveMixer extends AudioWorkletProcessor {
  constructor({ processorOptions: { module, plan, frames, stems } }) {
    super();
    const wasm = new WebAssembly.Instance(module).exports;
    const request = wasm.neume_request(plan.length);
    if (!request) throw new Error("Mixer settings exceed the worklet limit.");
    new Uint8Array(wasm.memory.buffer, request, plan.length).set(plan);
    const input = wasm.neume_mix_init(sampleRate, stems);
    if (!input) throw new Error("Could not initialize the mixer.");
    this.wasm = wasm;
    this.input = input / 4;
    this.memory = new Float32Array(wasm.memory.buffer);
    this.frames = frames;
    this.stems = stems;
    this.cursor = 0;
    this.held = [];
    this.boundary = Infinity;
    this.serial = 0;
    this.port.onmessage = ({ data }) => {
      if (data.clock) {
        this.clock = data.clock;
      } else if (data.samples) {
        this.samples = data.samples;
        this.port.postMessage("ready");
      } else if (data.close) {
        this.closed = true;
        this.samples = null;
      } else if (data.releaseMidi) {
        this.held = this.held.filter(move => !move.midi || (data.id !== undefined && move.id !== data.id));
        if (!this.held.length) this.boundary = Infinity;
      } else if (data.moves) {
        for (const move of data.moves) {
          if (move.downbeat) {
            const old = this.held.findIndex(item => item.id === move.id);
            if (old >= 0) this.held[old] = move;
            else {
              this.held.push(move);
              // Sample simultaneous gestures in score order, even when the
              // musician first turns the knobs in the opposite order.
              this.held.sort((a, b) => a.id - b.id);
            }
            if (!Number.isFinite(this.boundary)) this.nextBar(currentFrame);
          } else {
            this.apply(move);
          }
        }
      } else {
        this.serial = data.serial ?? this.serial;
        if (data.reset) {
          wasm.neume_mix_reset_routes();
          this.held.length = 0;
          this.boundary = Infinity;
          data.reset.forEach((level, index) => wasm.neume_mix_adjust(index, level));
        } else {
          wasm.neume_mix_adjust(data.index, data.value);
        }
        if (this.memory.buffer !== wasm.memory.buffer) this.memory = new Float32Array(wasm.memory.buffer);
      }
    };
  }

  nextBar(frame) {
    const { at } = nextLaunch(this.clock, "bar", frame / sampleRate, 0);
    this.boundary = Math.max(frame, Math.round(at * sampleRate));
  }

  apply({ index, route, gesture, cc }) {
    if (index !== undefined) {
      const value = this.wasm.neume_mix_knob(index, cc);
      if (Number.isFinite(value)) this.port.postMessage({ index, value, serial: this.serial });
    } else {
      const ptr = this.wasm.neume_mix_cc(route, gesture, cc);
      if (!ptr) return;
      const offset = ptr / 4;
      const levels = this.memory.slice(offset, offset + this.clock.outputs[route].length);
      this.port.postMessage({ route, levels, serial: this.serial });
    }
  }

  process(inputs, outputs) {
    if (this.closed) return false;
    const gate = inputs[0][0];
    if (!this.samples || !gate) return true;
    let begin = 0;
    while (begin < gate.length && !gate[begin]) begin++;
    let end = gate.length;
    while (end > begin && !gate[end - 1]) end--;
    const left = outputs[0][0];
    const right = outputs[0][1];
    while (begin < end) {
      const frame = currentFrame + begin;
      if (frame >= this.boundary) {
        // Sample each held gesture once per bar, including across repeats.
        for (const move of this.held) this.apply(move);
        this.nextBar(frame + 1);
      }
      const count = Math.min(128, end - begin, this.frames - this.cursor, this.boundary - frame);
      for (let stem = 0; stem < this.stems; stem++) {
        const source = (stem * this.frames + this.cursor) * 2;
        const target = this.input + stem * 256;
        for (let i = 0; i < count * 2; i++) this.memory[target + i] = this.samples[source + i];
      }
      const output = this.wasm.neume_mix_process(count) / 4;
      for (let i = 0; i < count; i++) {
        left[begin + i] = this.memory[output + i * 2];
        right[begin + i] = this.memory[output + i * 2 + 1];
      }
      begin += count;
      this.cursor = (this.cursor + count) % this.frames;
    }
    return true;
  }
}

registerProcessor("neume-live-mix", LiveMixer);
