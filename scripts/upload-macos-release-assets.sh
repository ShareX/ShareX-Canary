#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'USAGE'
Usage: upload-macos-release-assets.sh --tag vX.Y.Z (--run-id ID | --artifact-dir DIR) [options]

Trusted operator transfer script: downloads macOS ARM64 packages from a completed
manual dispatch staging draft release in private `ShareX/ShareX-GPUI-macos-ci`
(no tokens exposed to public workflows), verifies exact commit SHA + SHA256 checksums,
merges `macos-arm64-app` into the draft release's `sharex-release.json`, uploads
`.dmg`, `.zip`, and the updated `sharex-release.json` to the draft GitHub Release on
`ShareX/ShareX-Canary`, and rebuilds the release body's inline changelog and sorted
`### Checksums (SHA-256)` table across all assets.

Options:
  --tag <vX.Y.Z>              Release tag on the public repo (required)
  --repo <owner/name>         Public repo (default: ShareX/ShareX-Canary)
  --private-repo <owner/name> Private companion CI repo (default: ShareX/ShareX-GPUI-macos-ci)
  --run-id <id>               Completed workflow_dispatch run ID in the private repo
  --artifact-dir <dir>        Use an already-downloaded artifact directory (offline verification)
  --expected-sha <40-hex>     Required commit SHA when using --artifact-dir offline with --dry-run
  --manifest <path>           Optional existing sharex-release.json for offline --dry-run merge check
  --changelog <path>          Path to CHANGELOG.md (default: <repo-root>/CHANGELOG.md)
  --dry-run                   Validate everything without uploading or editing the release
  --allow-published           Permit updating a non-draft release (refused by default)
  -h, --help                  Show this help
USAGE
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." >/dev/null 2>&1 && pwd)"
MANIFEST_SCRIPT="$SCRIPT_DIR/build-release-manifest.py"
BODY_SCRIPT="$SCRIPT_DIR/build-release-body.py"

TAG=""
REPO="ShareX/ShareX-Canary"
PRIVATE_REPO="ShareX/ShareX-GPUI-macos-ci"
RUN_ID=""
ARTIFACT_DIR=""
EXPECTED_SHA=""
OFFLINE_MANIFEST=""
CHANGELOG_PATH="$REPO_ROOT/CHANGELOG.md"
DRY_RUN=0
ALLOW_PUBLISHED=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tag)
      [[ $# -ge 2 ]] || { echo "Error: --tag requires a value." >&2; exit 2; }
      TAG="$2"
      shift 2
      ;;
    --repo)
      [[ $# -ge 2 ]] || { echo "Error: --repo requires owner/name." >&2; exit 2; }
      REPO="$2"
      shift 2
      ;;
    --private-repo)
      [[ $# -ge 2 ]] || { echo "Error: --private-repo requires owner/name." >&2; exit 2; }
      PRIVATE_REPO="$2"
      shift 2
      ;;
    --run-id)
      [[ $# -ge 2 ]] || { echo "Error: --run-id requires a numeric ID." >&2; exit 2; }
      RUN_ID="$2"
      shift 2
      ;;
    --artifact-dir)
      [[ $# -ge 2 ]] || { echo "Error: --artifact-dir requires a directory path." >&2; exit 2; }
      ARTIFACT_DIR="$2"
      shift 2
      ;;
    --expected-sha)
      [[ $# -ge 2 ]] || { echo "Error: --expected-sha requires a 40-hex SHA." >&2; exit 2; }
      EXPECTED_SHA="$2"
      shift 2
      ;;
    --manifest)
      [[ $# -ge 2 ]] || { echo "Error: --manifest requires a file path." >&2; exit 2; }
      OFFLINE_MANIFEST="$2"
      shift 2
      ;;
    --changelog)
      [[ $# -ge 2 ]] || { echo "Error: --changelog requires a file path." >&2; exit 2; }
      CHANGELOG_PATH="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --allow-published)
      ALLOW_PUBLISHED=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unknown argument '$1'." >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "Error: --tag must match vX.Y.Z or vX.Y.Z-prerelease (got: '$TAG')." >&2
  exit 2
fi
if [[ ! "$REPO" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "Error: invalid --repo '$REPO'." >&2
  exit 2
fi
if [[ ! "$PRIVATE_REPO" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "Error: invalid --private-repo '$PRIVATE_REPO'." >&2
  exit 2
fi
if [[ -n "$RUN_ID" && -n "$ARTIFACT_DIR" ]] || [[ -z "$RUN_ID" && -z "$ARTIFACT_DIR" ]]; then
  echo "Error: pass exactly one of --run-id or --artifact-dir." >&2
  exit 2
fi
if [[ -n "$RUN_ID" && ! "$RUN_ID" =~ ^[0-9]+$ ]]; then
  echo "Error: --run-id must be numeric (got: '$RUN_ID')." >&2
  exit 2
fi
if [[ -n "$EXPECTED_SHA" && ! "$EXPECTED_SHA" =~ ^[0-9a-f]{40}$ ]]; then
  echo "Error: --expected-sha must be a lowercase 40-hex commit SHA." >&2
  exit 2
fi

for cmd in python3; do
  command -v "$cmd" >/dev/null 2>&1 || { echo "Error: required command not found: $cmd" >&2; exit 1; }
done
if [[ $DRY_RUN -eq 0 || -n "$RUN_ID" ]]; then
  for cmd in gh jq; do
    command -v "$cmd" >/dev/null 2>&1 || { echo "Error: required command not found: $cmd" >&2; exit 1; }
  done
fi

VERSION="${TAG#v}"
ARTIFACT_NAME="ShareX-Canary-${VERSION}-macos-arm64"
DMG_NAME="${ARTIFACT_NAME}.dmg"
ZIP_NAME="${ARTIFACT_NAME}.zip"
MANIFEST_NAME="sharex-release.json"
STAGING_TAG="staging-sharex-canary-${VERSION}-run-${RUN_ID}"

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

TAG_COMMIT_SHA="$EXPECTED_SHA"
release_json=""
if [[ $DRY_RUN -eq 0 || -n "$RUN_ID" ]]; then
  release_json="$(gh release view "$TAG" --repo "$REPO" --json isDraft,url,name,body,assets)"
  is_draft="$(printf '%s' "$release_json" | jq -r '.isDraft')"
  if [[ "$is_draft" != "true" && $ALLOW_PUBLISHED -eq 0 ]]; then
    echo "Error: release '$TAG' on '$REPO' is already published (isDraft=$is_draft). Refusing to modify without --allow-published." >&2
    exit 1
  fi

  ref_json="$(gh api "repos/${REPO}/git/ref/tags/${TAG}")"
  obj_type="$(printf '%s' "$ref_json" | jq -r '.object.type')"
  obj_sha="$(printf '%s' "$ref_json" | jq -r '.object.sha')"
  if [[ "$obj_type" == "tag" ]]; then
    TAG_COMMIT_SHA="$(gh api "repos/${REPO}/git/tags/${obj_sha}" --jq '.object.sha')"
  elif [[ "$obj_type" == "commit" ]]; then
    TAG_COMMIT_SHA="$obj_sha"
  else
    echo "Error: unexpected tag object type '$obj_type' for '$TAG'." >&2
    exit 1
  fi
  if [[ -n "$EXPECTED_SHA" && "$EXPECTED_SHA" != "$TAG_COMMIT_SHA" ]]; then
    echo "Error: --expected-sha ($EXPECTED_SHA) does not match tag '$TAG' commit ($TAG_COMMIT_SHA)." >&2
    exit 1
  fi

  compare_status="$(gh api "repos/${REPO}/compare/develop...${TAG_COMMIT_SHA}" --jq '.status')"
  if [[ "$compare_status" != "identical" && "$compare_status" != "behind" ]]; then
    echo "Error: tag '$TAG' commit $TAG_COMMIT_SHA is not reachable from '$REPO' develop (status=$compare_status)." >&2
    exit 1
  fi
fi

if [[ -n "$RUN_ID" ]]; then
  run_json="$(gh run view "$RUN_ID" --repo "$PRIVATE_REPO" --json status,conclusion,event,workflowName,url)"
  run_status="$(printf '%s' "$run_json" | jq -r '.status')"
  run_conclusion="$(printf '%s' "$run_json" | jq -r '.conclusion')"
  run_event="$(printf '%s' "$run_json" | jq -r '.event')"
  run_workflow="$(printf '%s' "$run_json" | jq -r '.workflowName')"
  if [[ "$run_status" != "completed" || "$run_conclusion" != "success" ]]; then
    echo "Error: private run $RUN_ID is not green (status=$run_status, conclusion=$run_conclusion)." >&2
    exit 1
  fi
  if [[ "$run_event" != "workflow_dispatch" ]]; then
    echo "Error: private run $RUN_ID event must be workflow_dispatch (got: $run_event)." >&2
    exit 1
  fi
  if [[ "$run_workflow" != "ShareX-Canary macOS CI" ]]; then
    echo "Error: private run $RUN_ID workflow mismatch (expected 'ShareX-Canary macOS CI', got: '$run_workflow')." >&2
    exit 1
  fi

  # Fetch the private draft staging release directly via the Releases API (works for drafts).
  staging_json="$tmp_dir/staging-releases.json"
  gh api --paginate "repos/${PRIVATE_REPO}/releases?per_page=100" > "$staging_json"

  staging_assets_file="$tmp_dir/staging-assets.json"
  python3 - "$staging_json" "$STAGING_TAG" "$DMG_NAME" "$ZIP_NAME" "$staging_assets_file" <<'PY'
import json, sys
from pathlib import Path

raw = Path(sys.argv[1]).read_text(encoding="utf-8")
staging_tag, dmg_name, zip_name, out_path = sys.argv[2:]

# `gh api --paginate` concatenates JSON arrays when there are multiple pages.
decoder = json.JSONDecoder()
pos = 0
releases = []
while pos < len(raw):
    while pos < len(raw) and raw[pos].isspace():
        pos += 1
    if pos >= len(raw):
        break
    obj, pos = decoder.raw_decode(raw, pos)
    if isinstance(obj, list):
        releases.extend(obj)
    else:
        releases.append(obj)

matches = [r for r in releases if r.get("tag_name") == staging_tag]
if len(matches) != 1:
    raise SystemExit(
        f"Error: expected exactly 1 staging release tagged '{staging_tag}', found {len(matches)}."
    )
rel = matches[0]
expected = {dmg_name, zip_name, "SHA256SUMS.txt", "metadata.json"}
assets = rel.get("assets") or []
by_name = {}
for asset in assets:
    name = asset.get("name")
    if name in by_name:
        raise SystemExit(f"Error: staging release '{staging_tag}' has duplicate asset '{name}'.")
    by_name[name] = {"id": asset["id"], "size": asset["size"], "digest": asset.get("digest") or ""}

if set(by_name.keys()) != expected:
    raise SystemExit(
        f"Error: staging release '{staging_tag}' assets mismatch.\n"
        f"  expected: {sorted(expected)}\n"
        f"  actual:   {sorted(by_name.keys())}"
    )

Path(out_path).write_text(json.dumps(by_name, indent=2), encoding="utf-8")
PY

  pkg_dir="$tmp_dir/artifact"
  mkdir -p "$pkg_dir"
  for asset_name in "$DMG_NAME" "$ZIP_NAME" "SHA256SUMS.txt" "metadata.json"; do
    asset_id="$(jq -r --arg n "$asset_name" '.[$n].id' "$staging_assets_file")"
    asset_size="$(jq -r --arg n "$asset_name" '.[$n].size' "$staging_assets_file")"
    asset_digest="$(jq -r --arg n "$asset_name" '.[$n].digest' "$staging_assets_file")"
    dest="$pkg_dir/$asset_name"
    gh api -H "Accept: application/octet-stream" "repos/${PRIVATE_REPO}/releases/assets/${asset_id}" > "$dest"
    python3 - "$dest" "$asset_name" "$asset_size" "$asset_digest" <<'PY'
import hashlib, sys
from pathlib import Path

path = Path(sys.argv[1])
name, expected_size_s, expected_digest = sys.argv[2:]
expected_size = int(expected_size_s)
actual_size = path.stat().st_size
if actual_size != expected_size:
    raise SystemExit(f"Error: downloaded {name} size mismatch (expected {expected_size}, got {actual_size})")
if expected_digest.startswith("sha256:"):
    want = expected_digest.split(":", 1)[1].upper()
    got = hashlib.sha256(path.read_bytes()).hexdigest().upper()
    if got != want:
        raise SystemExit(f"Error: downloaded {name} digest mismatch (expected {want}, got {got})")
PY
  done
else
  pkg_dir="$ARTIFACT_DIR"
  [[ -d "$pkg_dir" ]] || { echo "Error: --artifact-dir does not exist: $pkg_dir" >&2; exit 1; }
fi

if [[ -z "$TAG_COMMIT_SHA" ]]; then
  echo "Error: --expected-sha is required for offline --artifact-dir --dry-run verification." >&2
  exit 2
fi

verified_json="$(
  python3 - "$pkg_dir" "$REPO" "$VERSION" "$TAG_COMMIT_SHA" "$DMG_NAME" "$ZIP_NAME" "$RUN_ID" <<'PY'
import hashlib, json, re, sys
from pathlib import Path

pkg = Path(sys.argv[1])
repo = sys.argv[2]
version = sys.argv[3]
expected_sha = sys.argv[4]
dmg_name = sys.argv[5]
zip_name = sys.argv[6]
expected_run_id = sys.argv[7]

expected_entries = {dmg_name, zip_name, "SHA256SUMS.txt", "metadata.json"}
actual_entries = {p.name for p in pkg.iterdir()}
if actual_entries != expected_entries:
    raise SystemExit(
        f"Error: artifact directory entries mismatch.\n"
        f"  expected: {sorted(expected_entries)}\n"
        f"  actual:   {sorted(actual_entries)}"
    )

for name in sorted(expected_entries):
    p = pkg / name
    if p.is_symlink() or not p.is_file():
        raise SystemExit(f"Error: artifact entry is not a regular file: {name}")
    if p.stat().st_size == 0:
        raise SystemExit(f"Error: artifact entry is empty: {name}")

meta = json.loads((pkg / "metadata.json").read_text(encoding="utf-8"))
checks = {
    "repo": repo,
    "version": version,
    "arch": "arm64",
    "target": "aarch64-apple-darwin",
    "commit_sha": expected_sha,
    "runner": "meepbook-macos",
}
for k, want in checks.items():
    got = meta.get(k)
    if got != want:
        raise SystemExit(f"Error: metadata.json field '{k}' mismatch (expected {want!r}, got {got!r})")
if meta.get("is_release") is not True:
    raise SystemExit(f"Error: metadata.json field 'is_release' must be true (got {meta.get('is_release')!r})")
if expected_run_id and str(meta.get("run_id", "")) != expected_run_id:
    raise SystemExit(f"Error: metadata.json field 'run_id' mismatch (expected {expected_run_id!r}, got {meta.get('run_id')!r})")

meta_files = meta.get("files")
if not isinstance(meta_files, dict) or set(meta_files.keys()) != {dmg_name, zip_name}:
    raise SystemExit(f"Error: metadata.json 'files' keys mismatch: {meta_files!r}")

sum_lines = [l.strip() for l in (pkg / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines() if l.strip()]
if len(sum_lines) != 2:
    raise SystemExit(f"Error: SHA256SUMS.txt must contain exactly 2 lines (got {len(sum_lines)})")

sums = {}
for line in sum_lines:
    m = re.match(r'^([0-9A-Fa-f]{64})  ([A-Za-z0-9._-]+)$', line)
    if not m:
        raise SystemExit(f"Error: malformed SHA256SUMS.txt line: {line!r}")
    sums[m.group(2)] = m.group(1).upper()

if set(sums.keys()) != {dmg_name, zip_name}:
    raise SystemExit(f"Error: SHA256SUMS.txt filenames mismatch: {sorted(sums.keys())}")

computed = {}
for name in (dmg_name, zip_name):
    digest = hashlib.sha256((pkg / name).read_bytes()).hexdigest().upper()
    meta_hash = str(meta_files[name]).upper()
    if digest != meta_hash:
        raise SystemExit(f"Error: SHA256 mismatch vs metadata.json for {name} (computed={digest}, metadata={meta_hash})")
    if digest != sums[name]:
        raise SystemExit(f"Error: SHA256 mismatch vs SHA256SUMS.txt for {name} (computed={digest}, sums={sums[name]})")
    computed[name] = digest

print(json.dumps({
    "repo": repo,
    "version": version,
    "commit_sha": expected_sha,
    "signed": meta.get("signed", "unknown"),
    "notarized": bool(meta.get("notarized", False)),
    "profile": meta.get("profile", "unknown"),
    "run_url": meta.get("run_url", ""),
    "files": computed,
}))
PY
)"

echo "Verified macOS artifact:"
python3 -c 'import json,sys; print(json.dumps(json.loads(sys.argv[1]), indent=2))' "$verified_json"

# Prepare a clean staging directory with only the macOS packages for manifest merging.
merge_dir="$tmp_dir/macos-packages"
mkdir -p "$merge_dir"
cp "$pkg_dir/$DMG_NAME" "$merge_dir/$DMG_NAME"
cp "$pkg_dir/$ZIP_NAME" "$merge_dir/$ZIP_NAME"

existing_manifest="$tmp_dir/existing-${MANIFEST_NAME}"
merged_manifest="$tmp_dir/${MANIFEST_NAME}"
have_manifest=0

if [[ -n "$OFFLINE_MANIFEST" ]]; then
  [[ -f "$OFFLINE_MANIFEST" ]] || { echo "Error: --manifest does not exist: $OFFLINE_MANIFEST" >&2; exit 1; }
  cp "$OFFLINE_MANIFEST" "$existing_manifest"
  have_manifest=1
elif [[ -n "$release_json" ]]; then
  manifest_asset_info="$(
    printf '%s' "$release_json" | python3 -c '
import json, sys
data = json.load(sys.stdin)
for asset in data.get("assets") or []:
    if asset.get("name") == "sharex-release.json":
        print(json.dumps({"api_url": asset.get("apiUrl", ""), "id": asset.get("id", ""), "digest": asset.get("digest") or ""}))
        raise SystemExit(0)
raise SystemExit("Error: draft release is missing sharex-release.json")
'
  )"
  # Resolve the numeric REST asset id (gh release view returns GraphQL id or apiUrl).
  draft_manifest_id="$(
    gh api --paginate "repos/${REPO}/releases?per_page=100" | python3 -c '
import json, sys
tag = sys.argv[1]
raw = sys.stdin.read()
decoder = json.JSONDecoder()
pos = 0
releases = []
while pos < len(raw):
    while pos < len(raw) and raw[pos].isspace():
        pos += 1
    if pos >= len(raw):
        break
    obj, pos = decoder.raw_decode(raw, pos)
    releases.extend(obj if isinstance(obj, list) else [obj])
matches = [r for r in releases if r.get("tag_name") == tag]
if len(matches) != 1:
    raise SystemExit(f"Error: expected 1 release tagged {tag!r} on repo, found {len(matches)}")
for asset in matches[0].get("assets") or []:
    if asset.get("name") == "sharex-release.json":
        print(asset["id"])
        raise SystemExit(0)
raise SystemExit(f"Error: release {tag!r} is missing sharex-release.json")
' "$TAG"
  )"
  gh api -H "Accept: application/octet-stream" "repos/${REPO}/releases/assets/${draft_manifest_id}" > "$existing_manifest"
  python3 - "$existing_manifest" "$manifest_asset_info" <<'PY'
import hashlib, json, sys
from pathlib import Path
path = Path(sys.argv[1])
info = json.loads(sys.argv[2])
digest = info.get("digest") or ""
if digest.startswith("sha256:"):
    want = digest.split(":", 1)[1].upper()
    got = hashlib.sha256(path.read_bytes()).hexdigest().upper()
    if got != want:
        raise SystemExit(f"Error: downloaded sharex-release.json digest mismatch (expected {want}, got {got})")
PY
  have_manifest=1
fi

manifest_sha256=""
if [[ $have_manifest -eq 1 ]]; then
  python3 "$MANIFEST_SCRIPT" \
    --dir "$merge_dir" \
    --version "$VERSION" \
    --merge-manifest "$existing_manifest" \
    --out "$merged_manifest"

  manifest_sha256="$(
    python3 - "$merged_manifest" "$ZIP_NAME" "$verified_json" <<'PY'
import hashlib, json, sys
from pathlib import Path

manifest_path = Path(sys.argv[1])
zip_name = sys.argv[2]
zip_sha_lower = json.loads(sys.argv[3])["files"][zip_name].lower()
data = json.loads(manifest_path.read_text(encoding="utf-8"))
matches = [a for a in data.get("artifacts", []) if a.get("id") == "macos-arm64-app"]
if len(matches) != 1:
    raise SystemExit(f"Error: merged manifest must contain exactly 1 macos-arm64-app entry (found {len(matches)})")
entry = matches[0]
if entry.get("file") != zip_name or entry.get("sha256") != zip_sha_lower or not entry.get("files"):
    raise SystemExit(f"Error: merged macos-arm64-app entry invalid: {entry.get('file')!r}")
print(hashlib.sha256(manifest_path.read_bytes()).hexdigest().upper())
PY
  )"
fi

if [[ $DRY_RUN -eq 1 ]]; then
  if [[ $have_manifest -eq 1 ]]; then
    echo "[dry-run] Merged $MANIFEST_NAME SHA256: $manifest_sha256"
  fi
  echo "[dry-run] Would upload $DMG_NAME, $ZIP_NAME, and updated $MANIFEST_NAME to $REPO release $TAG and rebuild release body."
  exit 0
fi

gh release upload "$TAG" --repo "$REPO" --clobber \
  "$pkg_dir/$DMG_NAME" \
  "$pkg_dir/$ZIP_NAME" \
  "$merged_manifest"

updated_json="$tmp_dir/updated-release.json"
gh release view "$TAG" --repo "$REPO" --json assets,body > "$updated_json"

updated_assets_file="$tmp_dir/updated-assets.json"
existing_body_file="$tmp_dir/existing-body.md"
python3 - "$updated_json" "$verified_json" "$MANIFEST_NAME" "$manifest_sha256" "$updated_assets_file" "$existing_body_file" <<'PY'
import json, sys
from pathlib import Path

updated = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
verified_files = dict(json.loads(sys.argv[2])["files"])
manifest_name = sys.argv[3]
manifest_sha256 = sys.argv[4]
assets_out = Path(sys.argv[5])
body_out = Path(sys.argv[6])

verified_files[manifest_name] = manifest_sha256
assets = updated.get("assets") or []
by_name = {}
for asset in assets:
    name = asset["name"]
    digest = asset.get("digest") or ""
    if not digest.startswith("sha256:"):
        raise SystemExit(f"Error: missing sha256 digest on release asset '{name}'")
    by_name[name] = digest.split(":", 1)[1].upper()

for name, expected in verified_files.items():
    if name not in by_name:
        raise SystemExit(f"Error: uploaded asset '{name}' missing from release asset list")
    if by_name[name] != expected:
        raise SystemExit(f"Error: GitHub asset digest mismatch for {name}: github={by_name[name]}, local={expected}")

assets_out.write_text(json.dumps({"assets": assets}, indent=2), encoding="utf-8")
body_out.write_text(updated.get("body") or "", encoding="utf-8")
PY

body_file="$tmp_dir/RELEASE_BODY.md"
python3 "$BODY_SCRIPT" \
  --version "$VERSION" \
  --tag "$TAG" \
  --changelog "$CHANGELOG_PATH" \
  --notes-from "$existing_body_file" \
  --assets-json "$updated_assets_file" \
  --out "$body_file"

gh release edit "$TAG" --repo "$REPO" --notes-file "$body_file"

final_json="$(gh release view "$TAG" --repo "$REPO" --json assets,body,url,isDraft)"
python3 - "$verified_json" "$MANIFEST_NAME" "$manifest_sha256" "$ALLOW_PUBLISHED" "$final_json" <<'PY'
import json, sys

expected_files = dict(json.loads(sys.argv[1])["files"])
manifest_name = sys.argv[2]
expected_files[manifest_name] = sys.argv[3]
allow_published = sys.argv[4] == "1"
final = json.loads(sys.argv[5])

if not allow_published and final.get("isDraft") is not True:
    raise SystemExit(f"Error: final release unexpectedly became published (isDraft={final.get('isDraft')!r})")

asset_digests = {}
for asset in final.get("assets") or []:
    digest = asset.get("digest") or ""
    asset_digests[asset["name"]] = digest.split(":", 1)[1].upper() if digest.startswith("sha256:") else ""

body = final.get("body") or ""
if "getsharex.com/changelog" in body:
    raise SystemExit("Error: final release body must not link to getsharex.com/changelog")

for name, digest in expected_files.items():
    if name not in asset_digests:
        raise SystemExit(f"Error: final release missing asset {name}")
    if asset_digests[name] != digest:
        raise SystemExit(f"Error: final release digest mismatch for {name}: github={asset_digests[name]}, local={digest}")
    if f"| {name} | `{digest}` |" not in body:
        raise SystemExit(f"Error: final release body missing verified SHA256 row for {name}")

print(f"OK: updated {final['url']} (isDraft={final['isDraft']}, total_assets={len(asset_digests)})")
PY
