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
