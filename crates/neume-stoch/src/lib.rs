//! Reproducible stochastic primitives for composition and performance.

#![doc(html_root_url = "https://docs.rs/neume-stoch/0.2.0")]

pub mod kernel;
pub mod mass;
pub mod seed;
pub mod sieve;
pub mod walk;

pub use kernel::{
    KernelError, MarkovChain, SeededBitCoalgebra, SeededBitState, SeededBitTransition, Smoothing,
    StochKernel,
};
pub use mass::{Mass, MassError};
pub use seed::{SeedLabel, SeedPath};
pub use sieve::{
    MAX_NORMAL_PERIOD, Residue, Sieve, SieveError, SieveNormal, condition_mass, membership,
};
pub use walk::{
    Boundary, DynBoundary, DynGisWalk, DynWalkGis, GisWalk, GroupStep, GroupoidStep, GroupoidWalk,
    WalkError,
};
