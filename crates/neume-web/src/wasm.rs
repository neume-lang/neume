//! Byte and sample exchange in WebAssembly's instance-owned linear memory.

#![allow(unsafe_code)] // C ABI export attributes. Rust dereferences only its own slices.

use std::cell::RefCell;

use crate::{MAX_REQUEST_BYTES, Workbench};

#[derive(Default)]
struct Instance {
    engine: Workbench,
    input: Vec<u8>,
    output: Vec<u8>,
}

thread_local! {
    static INSTANCE: RefCell<Instance> = RefCell::new(Instance::default());
}

#[unsafe(no_mangle)]
extern "C" fn neume_request(size: usize) -> *mut u8 {
    INSTANCE.with_borrow_mut(|instance| {
        if size == 0 || size > MAX_REQUEST_BYTES {
            instance.input.clear();
            return std::ptr::null_mut();
        }
        instance.input.resize(size, 0);
        instance.input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_dispatch() -> usize {
    INSTANCE.with_borrow_mut(|instance| {
        instance.output = instance.engine.dispatch(&instance.input);
        instance.output.len()
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_response() -> *const u8 {
    INSTANCE.with_borrow(|instance| instance.output.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn neume_audio() -> *const f32 {
    INSTANCE.with_borrow(|instance| instance.engine.audio().as_ptr())
}

// A worklet uses its own Wasm instance, independent of the compiler worker.
// All scratch space and processors are installed before the transport starts.
use crate::preview::BLOCK_FRAMES;
use crate::preview_mix::LoopMixer;

type Block = [f32; BLOCK_FRAMES * 2];

struct LiveMix {
    mixer: LoopMixer,
    inputs: Vec<Block>,
    output: Block,
    levels: [f32; neume_dsl::MAX_PERFORMANCE_LANES],
}

thread_local! {
    static LIVE: RefCell<Option<LiveMix>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_init(rate: u32, stems: usize) -> *mut f32 {
    let Ok(plan) = INSTANCE.with_borrow(|instance| serde_json::from_slice(&instance.input)) else {
        return std::ptr::null_mut();
    };
    let Ok(mixer) = LoopMixer::build(rate as f32, plan) else {
        return std::ptr::null_mut();
    };
    if stems == 0 || stems != mixer.stem_count() {
        return std::ptr::null_mut();
    }
    LIVE.with_borrow_mut(|state| {
        state
            .insert(LiveMix {
                mixer,
                inputs: vec![[0.0; BLOCK_FRAMES * 2]; stems],
                output: [0.0; BLOCK_FRAMES * 2],
                levels: [0.0; neume_dsl::MAX_PERFORMANCE_LANES],
            })
            .inputs
            .as_flattened_mut()
            .as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_adjust(index: usize, value: f32) -> bool {
    LIVE.with_borrow_mut(|state| {
        state
            .as_mut()
            .is_some_and(|live| live.mixer.adjust(index, value))
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_process(frames: usize) -> *const f32 {
    LIVE.with_borrow_mut(|state| {
        let Some(live) = state else {
            return std::ptr::null();
        };
        if frames == 0 || frames > BLOCK_FRAMES {
            return std::ptr::null();
        }
        live.mixer
            .process_stems(&live.inputs, &mut live.output[..frames * 2]);
        live.output.as_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_cc(route: usize, gesture: usize, cc: u8) -> *const f32 {
    LIVE.with_borrow_mut(|state| {
        let Some(live) = state else {
            return std::ptr::null();
        };
        if live
            .mixer
            .receive(route, gesture, cc, &mut live.levels)
            .is_some()
        {
            live.levels.as_ptr()
        } else {
            std::ptr::null()
        }
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_knob(index: usize, cc: u8) -> f32 {
    LIVE.with_borrow_mut(|state| {
        state
            .as_mut()
            .and_then(|live| live.mixer.knob(index, cc))
            .unwrap_or(f32::NAN)
    })
}

#[unsafe(no_mangle)]
extern "C" fn neume_mix_reset_routes() {
    LIVE.with_borrow_mut(|state| {
        if let Some(live) = state {
            live.mixer.reset_routes();
        }
    });
}
