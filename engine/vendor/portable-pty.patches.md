# portable-pty local patches

`vendor/portable-pty` is the crate from crates.io, version 0.9.0, without its `Cargo.lock` and examples. To update it, copy
the new version over it and apply the patches again with `patch -p1`.

## 0001 keep exec errors

patch: `vendor/patches/portable-pty/0001-keep-exec-errors.patch`

testingterm issue: https://github.com/zenbu-labs/testingterm/issues/134

reported upstream: no

reason: before it runs the program, the new process closes every open file above 2. One of them is the pipe Rust's standard
library reports a failed exec through, so the process aborted with a Rust error message instead. The patch marks the files
close-on-exec, so the program still starts without them.

verification: `pnpm test`, "a script whose interpreter is missing names it and exits with 127"
