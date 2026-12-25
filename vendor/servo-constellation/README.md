# servo-constellation, with 9Flow's changes

Version 0.9.0 of the part of Servo that starts pages, under the [MPL 2.0](https://mozilla.org/MPL/2.0/) like the original,
without its tests. Each change is marked `9Flow:` in the code. `profiles.rs` is new.

Servo has one set of cookies and site data. Here every WebView can have a profile, a folder with network and storage threads of
its own, so that each bot of 9Flow has its own sign-ins. Pages of two profiles do not hear each other's storage events or
broadcast channels.

For a new Servo version: copy its `servo-constellation` here, make the marked changes again, and set the version in `Cargo.toml`.
To see the changes: `diff -r ~/.cargo/registry/src/*/servo-constellation-0.9.0 vendor/servo-constellation`
