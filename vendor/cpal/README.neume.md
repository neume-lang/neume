# CPAL WASAPI enumerator

## Upstream source

This copy uses CPAL 0.17.3 from commit
`fd3b945bffcaa493fa7cb5ceddf9db1f9330fd30`. The crates.io archive
SHA-256 is `d8942da362c0f0d895d7cac616263f2f9424edc5687364dfd1d25ef7eba506d7`.
[CPAL v0.17.3](https://github.com/RustAudio/cpal/releases/tag/v0.17.3)

## Why Neume uses this copy

A WASAPI enumerator belongs to the COM apartment of its creating thread.
If that apartment has closed, a call on another thread can fail when it
reuses the cached handle.

In this copy, `src/host/wasapi/device.rs` creates a fresh enumerator
for each enumeration or default device lookup. The Windows test
repeats the enumeration from two successive threads in one process.
[Upstream report](https://github.com/RustAudio/cpal/issues/1302)
