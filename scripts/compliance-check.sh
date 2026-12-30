#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Automated DLDesktop compliance check:
#   1. Verifies zero Android platform leakage inside DLDesktop code/scripts.
#   2. Scans source files for forbidden proprietary trademarks / Apple references.
#   3. Verifies LICENSE-MIT, LICENSE-APACHE, deny.toml, and legal/ documents exist.
#   4. Optionally generates a CycloneDX 1.5 JSON SBOM directly from Cargo.lock (`--sbom`).

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GEN_SBOM=0
SBOM_OUT="$ROOT/target/sbom.cdx.json"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --sbom) GEN_SBOM=1; shift ;;
        --out) SBOM_OUT="${2:?missing --out value}"; shift 2 ;;
        *) echo "ERROR: unknown flag $1" >&2; exit 2 ;;
    esac
done

echo "==> 1. Checking required legal/licensing files..."
for f in LICENSE-MIT LICENSE-APACHE deny.toml \
    legal/IP_POLICY.md legal/CLEAN_ROOM_POLICY.md legal/ASSET_PROVENANCE.md \
    legal/THIRD_PARTY_LICENSES.md legal/TRADEMARK_POLICY.md legal/DESIGN_ORIGINALITY.md; do
    [[ -f "$ROOT/$f" ]] || { echo "ERROR: missing $f" >&2; exit 1; }
done

echo "==> 2. Checking zero Android implementation leakage in DLDesktop..."
ANDROID_HITS="$(grep -rnE 'AHardwareBuffer|EGL_ANDROID_image_native_buffer|EGL_ANDROID_native_fence_sync|libandroid\.so|/run/android-bridge|ANativeWindow|android-bridge' \
    "$ROOT/crates" "$ROOT/apps" "$ROOT/sdk" "$ROOT/packaging" "$ROOT/scripts" \
    --exclude='compliance-check.sh' \
    --exclude='check-architecture-boundaries.sh' \
    --exclude='test-architecture-boundaries.sh' || true)"
if [[ -n "$ANDROID_HITS" ]]; then
    echo "ERROR: Android leakage detected in DLDesktop:" >&2
    echo "$ANDROID_HITS" >&2
    exit 1
fi

echo "==> 3. Checking clean-room branding (no Apple/macOS/Golden Gate/Finder/Spotlight in code)..."
BRAND_HITS="$(grep -rniE '\b(macos|appkit|golden gate|sf pro|san francisco|finder|spotlight)\b' \
    "$ROOT/crates" "$ROOT/apps" "$ROOT/sdk" "$ROOT/packaging" \
    --exclude='NOTICE.txt' || true)"
if [[ -n "$BRAND_HITS" ]]; then
    echo "ERROR: Disallowed third-party brand reference in code:" >&2
    echo "$BRAND_HITS" >&2
    exit 1
fi

if [[ "$GEN_SBOM" -eq 1 ]]; then
    echo "==> 4. Generating CycloneDX 1.5 JSON SBOM from Cargo.lock -> $SBOM_OUT"
    mkdir -p "$(dirname "$SBOM_OUT")"
    python3 - "$ROOT/Cargo.lock" "$SBOM_OUT" <<'PY'
import json, re, sys
lock_path, out_path = sys.argv[1], sys.argv[2]
with open(lock_path, "r", encoding="utf-8") as f:
    text = f.read()
components = []
for block in text.split("[[package]]")[1:]:
    m_name = re.search(r'^name\s*=\s*"([^"]+)"', block, re.M)
    m_ver = re.search(r'^version\s*=\s*"([^"]+)"', block, re.M)
    m_src = re.search(r'^source\s*=\s*"([^"]+)"', block, re.M)
    if m_name and m_ver:
        components.append({
            "type": "library",
            "name": m_name.group(1),
            "version": m_ver.group(1),
            "purl": f"pkg:cargo/{m_name.group(1)}@{m_ver.group(1)}",
            "scope": "required" if m_src else "workspace",
        })
sbom = {
    "bomFormat": "CycloneDX",
    "specVersion": "1.5",
    "version": 1,
    "metadata": {"component": {"type": "application", "name": "DLDesktop", "version": "0.2.0"}},
    "components": components,
}
with open(out_path, "w", encoding="utf-8") as f:
    json.dump(sbom, f, indent=2)
print(f"Wrote {len(components)} components to {out_path}")
PY
fi

echo "==> Compliance checks PASSED!"
