# servo, with 9Flow's changes

Version 0.9.0 of Servo's API for programs that embed it, under the [MPL 2.0](https://mozilla.org/MPL/2.0/) like the original,
without its tests and examples. Each change is marked `9Flow:` in the code, in `servo.rs` and `webview.rs`:
`WebViewBuilder::profile` gives a WebView a folder of its own for cookies and site data, and `Servo::close_profile` writes it to
disk and ends its threads. See [servo-constellation](../servo-constellation) for the other half.

For a new Servo version: copy its `servo` here, make the marked changes again, and set the version in `Cargo.toml`.
To see the changes: `diff -r ~/.cargo/registry/src/*/servo-0.9.0 vendor/servo`
