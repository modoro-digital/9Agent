# servo-paint, with 9Flow's changes

Servo's painter, version 0.9.0, under the [MPL 2.0](https://mozilla.org/MPL/2.0/) like the original. Each change is marked
`9Flow:` in the code, in `painter.rs`, `webview_renderer.rs` and `paint.rs`. All tabs of 9Flow share one painter:

- Only the tab being drawn is in the picture.
- A tab with mouse input is in WebRender's scene too, beside the picture, so that agents can click in tabs nobody sees.
- The others are not drawn at all, and their pages go on working.

For a new Servo version: copy its `servo-paint` here, make the marked changes again, and set the version in `Cargo.toml`.
To see the changes: `diff -r ~/.cargo/registry/src/*/servo-paint-0.9.0 vendor/servo-paint`
