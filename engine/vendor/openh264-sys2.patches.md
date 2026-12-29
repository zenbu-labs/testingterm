# openh264-sys2 local patches

`vendor/openh264-sys2` is the crate from crates.io, version 0.9.10, without its `Cargo.lock`. To update it, copy the new
version over it and apply the patches again with `patch -p1`.

## 0001 no feature search when nothing scrolled

patch: `vendor/patches/openh264-sys2/0001-no-feature-search-without-scrolling.patch`

testingterm issue: https://github.com/zenbu-labs/testingterm/issues/120

reported upstream: no

reason: the scroll detector tries an offset of 0 first, so it reports a scroll for a screen that didn't move. The encoder
then hashes every 8x8 block of the picture to look for moved content, about two thirds of the cost of a still frame. The
patch asks for an offset other than 0, like the encoder already does where it picks the scroll's motion vector.

cost: the detector only looks at lines around the middle of the picture, so a small pane that scrolls elsewhere also
counts as an offset of 0. Its frames are 8 to 13% larger now, for about half the CPU.

It also rebuilds the crate when a file in `upstream` changes, which cargo doesn't do for this build script otherwise.

verification: `cargo test --release -p testingterm-core a_still_frame_costs_much_less_than_a_scrolled_one`
