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
    this.port.onmessage = ({ data }) => {
      if (data.samples) {
        this.samples = data.samples;
        this.port.postMessage("ready");
      } else if (data.close) {
        this.closed = true;
        this.samples = null;
      } else {
        wasm.neume_mix_adjust(data.index, data.value);
        if (this.memory.buffer !== wasm.memory.buffer) this.memory = new Float32Array(wasm.memory.buffer);
      }
    };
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
      const count = Math.min(128, end - begin, this.frames - this.cursor);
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
