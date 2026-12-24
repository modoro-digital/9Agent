#!/bin/sh
# Makes target/9Flow.app from a release build, for the kind of Mac it runs on.
#
# Left out on purpose: a paid Apple signature and notarizing. The app is signed for this computer only. A copy downloaded
# from the internet would be stopped by macOS until its owner allows it.
set -eu
cd "$(dirname "$0")/.."

cargo build --release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
binary=target/release/9flow
# What the parts of the engine were built for decides which macOS can run it.
oldest=$(otool -l "$binary" | awk '/minos/ { print $2; exit }')

app=target/9Flow.app
new=$(mktemp -d "$PWD/target/bundle.XXXXXX")/9Flow.app
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources"
cp "$binary" "$new/Contents/MacOS/9flow"
cp assets/logo/macos/9Flow.icns "$new/Contents/Resources/"
cp -R skills "$new/Contents/Resources/"
cp LICENSE "$new/Contents/Resources/"
cat > "$new/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key><string>9Flow</string>
	<key>CFBundleDisplayName</key><string>9Flow</string>
	<key>CFBundleIdentifier</key><string>com.modoro.9flow</string>
	<key>CFBundleExecutable</key><string>9flow</string>
	<key>CFBundleIconFile</key><string>9Flow</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$version</string>
	<key>CFBundleVersion</key><string>$version</string>
	<key>LSMinimumSystemVersion</key><string>$oldest</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
	<key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$new/Contents/Info.plist"
codesign --force --sign - "$new"
codesign --verify --strict "$new"

# The old one goes to the side first, so that a failed build never leaves half an app.
if [ -e "$app" ]; then mv "$app" "$(dirname "$new")/old.app"; fi
mv "$new" "$app"
echo "$PWD/$app, version $version, macOS $oldest or later"
