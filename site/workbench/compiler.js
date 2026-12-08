const encoder = new TextEncoder();
const decoder = new TextDecoder();

async function loadEngine() {
  const response = await fetch("./neume_web.wasm");
  if (!response.ok) throw new Error("The Neume compiler could not load.");
  const { instance } = response.headers.get("Content-Type")?.includes("application/wasm")
    ? await WebAssembly.instantiateStreaming(response)
    : await WebAssembly.instantiate(await response.arrayBuffer());
  return instance.exports;
}

const engine = loadEngine();

self.onmessage = async ({ data: { id, command } }) => {
  try {
    const wasm = await engine;
    const input = encoder.encode(JSON.stringify(command));
    const request = wasm.neume_request(input.length);
    if (!request) throw new Error("The source command exceeds the compiler's size limit.");
    new Uint8Array(wasm.memory.buffer, request, input.length).set(input);
    const size = wasm.neume_dispatch();
    const result = JSON.parse(decoder.decode(
      new Uint8Array(wasm.memory.buffer, wasm.neume_response(), size),
    ));
    if (result.status === "rendered") {
      result.samples = new Float32Array(wasm.memory.buffer, wasm.neume_audio(), 2 * result.frames).slice();
      self.postMessage({ id, result }, [result.samples.buffer]);
    } else {
      self.postMessage({ id, result });
    }
  } catch (error) {
    self.postMessage({ id, result: { status: "error", message: error.message } });
  }
};
