# Luma desktop integration

Derived under MIT from [nickel-uwu](https://github.com/shortontech/nickel/tree/5f17016f6c281feedef607075aedf5bb7b0abd32/crates/nickel-uwu), copyright 2026 Steven Horton. See LICENSE-MIT.

Only the Windows x64 desktop controller and presentation path are used. Diagnostics, external process probes, network downloads and writable symbol caches are omitted. The controller runs in a dedicated child under the lifetime of the owning shell. A mismatch of either system module disables this integration. The tables contain only the symbol entries used during validation of the specific Windows build. Never reuse them for a different image.
