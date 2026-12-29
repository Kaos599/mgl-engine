# Apple interface selection

Copied from the [0.7.0 crate](https://crates.io/crates/librqbit-dualstack-sockets/0.7.0) at upstream e2f221ca745c25c7790abb593ed260ce5a499fa1. The published crate checksum is `f7189f1ff66ca75055137a38b062ba7df9691d071b7172e5090997c62eb4b4de`. The upstream licence and attribution apply. Cargo registry bookkeeping and its standalone lockfile are excluded.

MGL changed the conditional compilation in src/bind_device.rs and src/bind_device/tests.rs. Apple targets use the existing macOS IPv4 and IPv6 interface-index bindings. Calling the Linux interface-name method on iOS failed with E0599 in socket2. No other implementation changes. Retire the workspace patch once an upstream version supports iOS and the ARM64 build passes.
