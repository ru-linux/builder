#!/bin/sh
# Full verification; never silently skip the real namespace/APKv3 integration test.
set -eu
: "${RULINUX_TEST_APK:?Set RULINUX_TEST_APK to the real ru-linux/apk-tools v3 binary}"
: "${RULINUX_TEST_ROOTFS:?Set RULINUX_TEST_ROOTFS to a provisioned disposable test rootfs}"
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
cargo test --locked
