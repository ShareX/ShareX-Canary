# ShareX Release Artifact Naming & Payload Reference

Release assets use a consistent `ShareX-Canary-<version>-<os>-<arch>` prefix across Windows, macOS, and Linux (`windows-`, `macos-`, `linux-`).

- **Tag:** `vX.Y.Z`
- **GitHub Release Title:** `ShareX X.Y.Z`

## Required Release Assets

### Windows

| Artifact | Purpose |
| --- | --- |
| `ShareX-Canary-X.Y.Z-windows-x64-setup.exe` | Windows x64 installer |
| `ShareX-Canary-X.Y.Z-windows-x64-portable.zip` | Windows x64 portable archive |
| `ShareX-Canary-X.Y.Z-windows-arm64-setup.exe` | Windows ARM64 installer |
| `ShareX-Canary-X.Y.Z-windows-arm64-portable.zip` | Windows ARM64 portable archive |

Optional store/dev channel assets (matching `ShareX/ShareX` `build.yml`):
- `ShareX-X.Y.Z-debug-x64.zip`, `ShareX-X.Y.Z-debug-arm64.zip`
- `ShareX-X.Y.Z-Steam-x64.zip`
- `ShareX-X.Y.Z-MicrosoftStore-x64.appx`, `ShareX-X.Y.Z-MicrosoftStore-arm64.appx`
- `ShareX-X.Y.Z-MicrosoftStore-debug-x64.appx`, `ShareX-X.Y.Z-MicrosoftStore-debug-arm64.appx`

### macOS

Built in the private companion repo `ShareX/ShareX-GPUI-macos-ci` (`.github/workflows/sharex-canary-macos.yml`, self-hosted `meepbook-macos` runner) and transferred into the draft release via `scripts/upload-macos-release-assets.sh --tag vX.Y.Z --run-id <RUN_ID>` before publishing. That script also merges `macos-arm64-app` into `sharex-release.json` and rebuilds the release body's `### Checksums (SHA-256)` table across all assets.

| Artifact | Purpose |
| --- | --- |
| `ShareX-Canary-X.Y.Z-macos-arm64.dmg` | macOS Apple Silicon disk image |
| `ShareX-Canary-X.Y.Z-macos-arm64.zip` | macOS Apple Silicon `.app` archive |

Intel macOS (`ShareX-Canary-X.Y.Z-macos-x64.dmg` / `.zip`) is deferred: Microsoft's ONNX Runtime NuGet package, which `sharex-onnx`'s build ships next to the executables, has no Intel macOS library.

### Linux

| Artifact | Purpose |
| --- | --- |
| `ShareX-Canary-X.Y.Z-linux-x64.tar.gz` | Linux x64 tarball |
| `ShareX-Canary-X.Y.Z-linux-x64.deb` | Debian/Ubuntu x64 package |
| `ShareX-Canary-X.Y.Z-linux-x64.rpm` | Fedora/RHEL x64 package |
| `ShareX-Canary-X.Y.Z-linux-x64.AppImage` | Linux x64 AppImage |
| `ShareX-Canary-X.Y.Z-linux-arm64.tar.gz` | Linux ARM64 tarball |
| `ShareX-Canary-X.Y.Z-linux-arm64.deb` | Debian/Ubuntu ARM64 package |
| `ShareX-Canary-X.Y.Z-linux-arm64.rpm` | Fedora/RHEL ARM64 package |
| `ShareX-Canary-X.Y.Z-linux-arm64.AppImage` | Linux ARM64 AppImage |

Optional when RPM signing is enabled:
- `RPM-GPG-KEY-ShareX.asc`

## Rust Binary Payload Checklist

Per `docs/rust/DEVELOPMENT.md`, a packaged Rust release folder ships:

- `sharex` (`sharex.exe` on Windows)
- `sharex-trigger` (`sharex-trigger.exe` on Windows)
- `sharexcli` (`sharexcli.exe` on Windows)
- `sharex-native-messaging-host` (`sharex-native-messaging-host.exe` on Windows)
- `host-manifest-chrome.json` and `host-manifest-firefox.json` (copied by `sharex-native-messaging-host/build.rs` on Windows)
- `ShareX_File_Icon.ico` (copied by `sharex/build.rs` on Windows)
- `Models/` (`PP-OCRv6_small_det` and `PP-OCRv6_small_rec`, copied by `sharex-ocr/build.rs`)
- `DirectML.dll` on Windows (copied by `ort` for the Background remover's GPU device)
- `Portable` (empty marker file at the root of `ShareX-Canary-X.Y.Z-windows-<arch>-portable.zip` so ShareX stores settings in `ShareX/` beside the executable)

## GitHub Release Body Format

Built by `scripts/build-release-body.py` from the matching version section in root `CHANGELOG.md` (falling back to GitHub's generated release notes if a tag has no `CHANGELOG.md` entry yet), matching the `v0.4.1` release format. Never link to the C# ShareX changelog on `getsharex.com/changelog`.

```markdown
### Highlights

- **Feature or fix:** Plain-language summary of what changed in this release.

### Checksums (SHA-256)

| File | SHA256 |
| --- | --- |
| ShareX-Canary-X.Y.Z-linux-arm64.AppImage | `<sha256>` |
| ShareX-Canary-X.Y.Z-windows-x64-portable.zip | `<sha256>` |
...
```

## Manual PowerShell Fallback (when bash is unavailable)

```powershell
# 1. Check branch and clean tree
git status -sb
git fetch --tags origin

# 2. Verify tag vX.Y.Z does not exist locally or remotely
git show-ref --verify --quiet "refs/tags/vX.Y.Z"
if ($LASTEXITCODE -eq 0) { throw "Tag vX.Y.Z already exists locally." }
git ls-remote --exit-code --tags origin "refs/tags/vX.Y.Z" | Out-Null
if ($LASTEXITCODE -eq 0) { throw "Tag vX.Y.Z already exists on origin." }

# 3. After updating CHANGELOG.md and Cargo.toml + Cargo.lock:
cargo test --workspace --lib --tests --bins --locked --profile ci
cargo check --release -p sharex -p sharex-launcher -p sharex-trigger -p sharexcli -p sharex-native-messaging-host --locked
python3 scripts/third-party-notices.py --check
git add CHANGELOG.md Cargo.toml Cargo.lock
git commit -m "chore(release): vX.Y.Z"
git push origin HEAD
git tag -a "vX.Y.Z" -m "Release vX.Y.Z"
git push origin "vX.Y.Z"

# 4. Monitor workflow, transfer meepbook macOS ARM64 assets to the draft release, then publish
gh run list --repo ShareX/ShareX-Canary --limit 10 --json databaseId,workflowName,headBranch,status,conclusion,url
Start-Sleep -Seconds 120
gh run view <run-id> --repo ShareX/ShareX-Canary --json status,conclusion,jobs,url
# Dispatch sharex-canary-macos.yml in ShareX/ShareX-GPUI-macos-ci with sha=<tag-commit>, version=X.Y.Z, profile=release-fast (or release), then run:
# bash ./scripts/upload-macos-release-assets.sh --tag "vX.Y.Z" --run-id <macos-run-id>
gh release view "vX.Y.Z" --repo ShareX/ShareX-Canary --json url,isDraft,isPrerelease,assets,body
# Stable tag (for a -rc, -alpha or -beta tag use: --draft=false --prerelease --latest=false)
gh release edit "vX.Y.Z" --repo ShareX/ShareX-Canary --draft=false --prerelease=false --latest

# 5. After a stable release only (not a pre-release): fast-forward main to the tag. Never force it.
git push origin "vX.Y.Z^{commit}:refs/heads/main"
```
