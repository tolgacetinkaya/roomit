#!/usr/bin/env bash
set -euo pipefail

version=$(node -p "require('./package.json').version")
bundle=target/aarch64-apple-darwin/release/bundle
app="$bundle/macos/Roomit.app"
binary="$app/Contents/MacOS/roomit"
dmg="$bundle/dmg/Roomit_${version}_aarch64.dmg"
mode=${1:-test}
case "$mode" in
  test) out=artifacts/macos-test ;;
  release)
    : "${APPLE_SIGNING_IDENTITY:?Set the Developer ID Application identity installed in the Mac keychain}"
    : "${APPLE_API_KEY:?Set the App Store Connect team key ID}" "${APPLE_API_ISSUER:?Set the issuer ID}" "${APPLE_API_KEY_PATH:?Set the private key file path}"
    [[ "$APPLE_SIGNING_IDENTITY" == "Developer ID Application: "* && -r "$APPLE_API_KEY_PATH" ]] || { echo "Expected a Developer ID Application identity and a readable notary key." >&2; exit 1; }
    out="artifacts/macos-release/v$version"
    npm run tauri -- build --ci --target aarch64-apple-darwin --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":false,"macOS":{"hardenedRuntime":true}}}'
    # Tauri notarizes and staples the app before including it in the signed DMG.
    for item in "$app" "$dmg"; do
      codesign --display --verbose=4 "$item" 2>&1 | grep -Fx "Authority=$APPLE_SIGNING_IDENTITY"
    done
    xcrun stapler validate "$app"
    spctl --assess --type execute --verbose "$app"
    codesign --verify --strict --verbose=2 "$dmg"
    xcrun notarytool submit "$dmg" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" --wait
    xcrun stapler staple "$dmg"
    xcrun stapler validate "$dmg"
    spctl --assess --type open --context context:primary-signature --verbose "$dmg"
    ;;
  *) echo "Usage: bash scripts/package-macos.sh [test|release]" >&2; exit 2 ;;
esac
mkdir -p "$out"
test "$(lipo -archs "$binary")" = arm64
codesign --verify --deep --strict --verbose=2 "$app"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" = "$version"
hdiutil verify "$dmg"
cp "$dmg" "$out/Roomit-${version}-macos-arm64.dmg"
# Tauri's macOS updater extracts an archive containing the .app bundle.
COPYFILE_DISABLE=1 tar -czf "$out/Roomit-${version}-macos-arm64.app.tar.gz" -C "$bundle/macos" Roomit.app

# Runner launch smoke test only; interactive device acceptance remains separate.
python3 - "$binary" <<'PY'
import subprocess, sys, time
process = subprocess.Popen([sys.argv[1]], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
try:
    time.sleep(8)
    if process.poll() is not None:
        out, err = process.communicate()
        raise SystemExit(f"App exited early: {process.returncode}\n{out.decode(errors='replace')}\n{err.decode(errors='replace')}")
    print("Native arm64 process remained running for 8 seconds; interactive UI not validated.")
finally:
    if process.poll() is None:
        process.terminate()
        try: process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
PY

node --input-type=module - "$out" "$mode" <<'JS'
import fs from 'node:fs';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
const [directory,mode]=process.argv.slice(2);
const version=JSON.parse(fs.readFileSync('package.json')).version;
const files=['.dmg','.app.tar.gz'].map(suffix=>'Roomit-'+version+'-macos-arm64'+suffix);
const records=files.map(file=>({file,bytes:fs.statSync(`${directory}/${file}`).size,sha256:createHash('sha256').update(fs.readFileSync(`${directory}/${file}`)).digest('hex')}));
fs.writeFileSync(`${directory}/SHA256SUMS.txt`,records.map(r=>`${r.sha256}  ${r.file}`).join('\n')+'\n');
const appleSigning=mode==='release'?'Developer ID; notarized and stapled':'ad-hoc; not notarized';
fs.writeFileSync(`${directory}/Roomit-build.json`,JSON.stringify({version,sourceCommit:execFileSync('git',['rev-parse','HEAD'],{encoding:'utf8'}).trim(),sourceTree:execFileSync('git',['rev-parse','HEAD^{tree}'],{encoding:'utf8'}).trim(),target:'aarch64-apple-darwin',builtAt:new Date().toISOString(),appleSigning,runnerLaunchSmokeTest:true,interactiveDeviceTest:false,files:records},null,2)+'\n');
JS
if [[ "$mode" == release ]]; then
  printf '%s\n' "Open the DMG, drag Roomit into Applications, eject the image, and launch Roomit from Applications." > "$out/READ-ME-FIRST.md"
else
  cp docs/MACOS-TESTING.md "$out/READ-ME-FIRST.md"
fi
