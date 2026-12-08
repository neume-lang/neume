//! Native and WebAssembly scheduling for the same full-package scores.

// WebAssembly exports a scalar fixture result without passing pointers.
#![cfg_attr(target_family = "wasm", allow(unsafe_code))]

use neume_dsl::Schedule;

const CYCLE_FLOWER: &str =
    include_str!("../../../examples/book/cyclic-interlocking/cycle-flower.neu");
const YAMAN: &str = include_str!("../../../examples/book/hindustani/04-yaman-in-teental.neu");
const RESPONSE: &str = include_str!("../../../examples/small/performance/yaman_lens_response.neu");

fn schedule(source: &str) -> Schedule {
    let program = neume_dsl::parse(source).expect("score parses");
    neume_standard::schedule(&program).expect("standard packages prepare the score")
}

fn score_digest() -> u64 {
    let cycle = schedule(CYCLE_FLOWER);
    assert_eq!(cycle.voices["cycle_flower"].len(), 168);
    assert_eq!(
        cycle.materializations["rendered"].segments()[0]
            .plan()
            .realization()
            .assignments()
            .len(),
        4
    );

    let yaman = schedule(YAMAN);
    assert_eq!(yaman.tuning.as_deref(), Some("sruti_22"));
    assert_eq!(yaman.scale, "yaman");
    assert_eq!(yaman.voices.len(), 3);

    let response = schedule(RESPONSE);
    let table = &response.performance_macros["response"];
    let (open, _) = table.step("landing", 0, 127).expect("open the phrase");
    let (_, together) = table.step("breath", open, 127).expect("delay its landing");
    assert_eq!(together, [3, 52]);

    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut update = |bytes: &[u8]| {
        for &byte in bytes {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for score in [&cycle, &yaman, &response] {
        update(&(score.voices.len() as u64).to_le_bytes());
        for (voice, pattern) in &score.voices {
            update(voice.as_bytes());
            update(&[0]);
            update(&(pattern.len() as u64).to_le_bytes());
            for event in pattern.events() {
                update(&event.start_tick().to_le_bytes());
                update(&event.duration_ticks().to_le_bytes());
                update(&[event.pitch(), event.velocity(), event.channel()]);
            }
        }
    }
    digest
}

/// Return the checked score digest to the WebAssembly runner.
#[cfg(target_family = "wasm")]
#[unsafe(no_mangle)]
pub extern "C" fn portable_score_digest() -> u64 {
    score_digest()
}

fn main() {
    #[cfg(not(target_family = "wasm"))]
    println!("{:016x}", score_digest());
}
