# servo-base, with 9Flow's changes

Version 0.9.0 of the part of Servo that the others share, under the [MPL 2.0](../LICENSE-MPL-2.0) like the original. Each change
is marked `9Flow:` in the code, in `lib.rs`: cookies and sign-ins go through `SEAL`, which 9Flow sets, on their way to disk and
back. See `src/vault.rs`.

For a new Servo version: copy its `servo-base` here, make the marked changes again, and set the version in `Cargo.toml`.
To see the changes: `diff -r ~/.cargo/registry/src/*/servo-base-0.9.0 vendor/servo-base`
