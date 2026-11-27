# WenLan integration of iced_wgpu 0.14.0

This directory contains the published crate's normalized Cargo manifest, README and source, with the MIT license from the corresponding upstream revision. The crate archive checksum is recorded in the WenLan Step 3.5 acceptance report. [Crate](https://crates.io/crates/iced_wgpu/0.14.0) · [Upstream revision](https://github.com/iced-rs/iced/tree/3997291f318a8bc06fa522f5579836fb3feb94df/wgpu)

The only source change is `max_bind_groups: 4` in `src/window/compositor.rs`. Vello Hybrid 0.0.5 uses WGSL bind groups 0 through 3 when rendering strips. iced's published window compositor explicitly requests a limit of two even when the hardware supports four. Its settings do not expose a device limit override. The resulting validation error occurs on the first Vello frame inside the real window. Cargo applies this local patch for both iced's transitive dependency and WenLan's direct dependency.

When upgrading, run the native window compositor integration test with a real adapter. The patch can be removed once the upstream device request supports all four bind groups.
