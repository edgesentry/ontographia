#!/usr/bin/env bash
# update-homebrew-formula.sh — regenerate Formula/ontographia.rb for a release
# tag and open or reuse a pull request against edgesentry/homebrew-tap.
#
# The formula installs the CLI as `otg` from the macOS arm64 and Linux x86_64
# archives produced by the Release workflow's build-cli job
# (ontographia-<version>-macos-arm64.tar.gz and
# ontographia-<version>-linux-x86_64.tar.gz). Windows archives are not used.
# Homebrew infers the version from the asset URL; do not set an explicit
# version field (brew audit --strict treats it as redundant).
#
# Usage:
#   HOMEBREW_TAP_TOKEN=<token> ./scripts/update-homebrew-formula.sh v1.2.3
#   ./scripts/update-homebrew-formula.sh --render --tag v1.2.3 \
#       --macos-sha256 <hex> --linux-sha256 <hex> [--output PATH]
#   HOMEBREW_TAP_TOKEN=<token> ./scripts/update-homebrew-formula.sh --apply \
#       --tag v1.2.3 --formula PATH --tap-url URL
#
# --render writes the formula to stdout (or --output) and does not use the
# network or HOMEBREW_TAP_TOKEN.
# --apply writes a pre-rendered formula to a local or remote tap and opens
# or reuses a pull request. It does not download release archives.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage:
  HOMEBREW_TAP_TOKEN=<token> $0 <tag> (e.g. v1.2.3)
  $0 --render --tag v1.2.3 --macos-sha256 <hex> --linux-sha256 <hex> [--output PATH]
  HOMEBREW_TAP_TOKEN=<token> $0 --apply --tag v1.2.3 --formula PATH --tap-url URL
EOF
}

is_release_tag() {
  [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]
}

is_sha256() {
  [[ "$1" =~ ^[0-9a-f]{64}$ ]]
}

digest_file() {
  if command -v sha256sum &>/dev/null; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

render_formula() {
  local version="${TAG_NAME#v}"
  local base_url="https://github.com/edgesentry/ontographia/releases/download/${TAG_NAME}"
  local macos_asset="ontographia-${version}-macos-arm64.tar.gz"
  local linux_asset="ontographia-${version}-linux-x86_64.tar.gz"
  cat <<FORMULA
class Ontographia < Formula
  desc "Multi-ontology deterministic Cypher 25 query builder"
  homepage "https://github.com/edgesentry/ontographia"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "${base_url}/${macos_asset}"
      sha256 "${SHA256_MACOS}"
    end
  end

  on_linux do
    on_intel do
      url "${base_url}/${linux_asset}"
      sha256 "${SHA256_LINUX}"
    end
  end

  def install
    # Prefer \`otg\`. Older archives only shipped \`ontographia\`; install that file as \`otg\`.
    # Homebrew may or may not strip the single top-level directory in the tarball.
    binary = [
      buildpath / "otg",
      *buildpath.glob("ontographia-*/otg"),
      buildpath / "ontographia",
      *buildpath.glob("ontographia-*/ontographia"),
    ].find(&:exist?)
    odie "Expected otg binary in release archive" if binary.nil?

    bin.install binary => "otg"
  end

  test do
    assert_match "otg #{version}", shell_output("#{bin}/otg --version")
  end
end
FORMULA
}

write_formula() {
  if [[ -n "${OUTPUT:-}" ]]; then
    render_formula > "${OUTPUT}"
  else
    render_formula
  fi
}

TAG_NAME=""
SHA256_MACOS=""
SHA256_LINUX=""
OUTPUT=""
RENDER=0
APPLY=0
FORMULA_FILE=""
TAP_URL=""

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
  exit 0
fi

if [[ "${1:-}" == "--render" || "${1:-}" == "--apply" ]]; then
  if [[ "${1}" == "--render" ]]; then
    RENDER=1
  else
    APPLY=1
  fi
  shift
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --tag)
        TAG_NAME="${2:-}"
        shift 2
        ;;
      --macos-sha256)
        SHA256_MACOS="${2:-}"
        shift 2
        ;;
      --linux-sha256)
        SHA256_LINUX="${2:-}"
        shift 2
        ;;
      --output)
        OUTPUT="${2:-}"
        shift 2
        ;;
      --formula)
        FORMULA_FILE="${2:-}"
        shift 2
        ;;
      --tap-url)
        TAP_URL="${2:-}"
        shift 2
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        echo "error: unknown argument: $1" >&2
        usage >&2
        exit 1
        ;;
    esac
  done
else
  if [[ $# -ne 1 ]]; then
    usage >&2
    exit 1
  fi
  TAG_NAME="$1"
fi

if [[ -z "${TAG_NAME}" ]]; then
  echo "error: --tag is required" >&2
  exit 1
fi
if ! is_release_tag "${TAG_NAME}"; then
  echo "error: tag must look like v1.2.3 (got ${TAG_NAME})" >&2
  exit 1
fi

if [[ "${RENDER}" -eq 1 ]]; then
  if ! is_sha256 "${SHA256_MACOS}"; then
    echo "error: --macos-sha256 must be a 64-character lowercase hex sha256" >&2
    exit 1
  fi
  if ! is_sha256 "${SHA256_LINUX}"; then
    echo "error: --linux-sha256 must be a 64-character lowercase hex sha256" >&2
    exit 1
  fi
  write_formula
  exit 0
fi

GH_TOKEN="${HOMEBREW_TAP_TOKEN:?HOMEBREW_TAP_TOKEN must be set}"
export GH_TOKEN

VERSION="${TAG_NAME#v}"
BASE_URL="https://github.com/edgesentry/ontographia/releases/download/${TAG_NAME}"
MACOS_ASSET="ontographia-${VERSION}-macos-arm64.tar.gz"
LINUX_ASSET="ontographia-${VERSION}-linux-x86_64.tar.gz"
BRANCH="ontographia-${TAG_NAME}"
DEFAULT_TAP_URL="https://x-access-token:${GH_TOKEN}@github.com/edgesentry/homebrew-tap.git"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "${WORK_DIR}"' EXIT
cd "${WORK_DIR}"

if [[ "${APPLY}" -eq 1 ]]; then
  if [[ -z "${FORMULA_FILE}" ]]; then
    echo "error: --formula is required with --apply" >&2
    exit 1
  fi
  if [[ ! -f "${FORMULA_FILE}" ]]; then
    echo "error: --formula is not a file: ${FORMULA_FILE}" >&2
    exit 1
  fi
  if [[ -z "${TAP_URL}" ]]; then
    echo "error: --tap-url is required with --apply" >&2
    exit 1
  fi
  cp "${FORMULA_FILE}" "${WORK_DIR}/ontographia.rb"
  OUTPUT="${WORK_DIR}/ontographia.rb"
else
  if [[ -n "${FORMULA_FILE}" || -n "${TAP_URL}" ]]; then
    echo "error: --formula and --tap-url are only valid with --apply" >&2
    exit 1
  fi
  TAP_URL="${HOMEBREW_TAP_GIT_URL:-${DEFAULT_TAP_URL}}"

  echo "Downloading release assets for ${TAG_NAME}..." >&2
  curl -fsSL -o "${MACOS_ASSET}" "${BASE_URL}/${MACOS_ASSET}"
  curl -fsSL -o "${LINUX_ASSET}" "${BASE_URL}/${LINUX_ASSET}"

  SHA256_MACOS="$(digest_file "${MACOS_ASSET}")"
  SHA256_LINUX="$(digest_file "${LINUX_ASSET}")"
  if ! is_sha256 "${SHA256_MACOS}" || ! is_sha256 "${SHA256_LINUX}"; then
    echo "error: failed to compute sha256 for release archives" >&2
    exit 1
  fi

  echo "macOS SHA256 : ${SHA256_MACOS}" >&2
  echo "Linux  SHA256: ${SHA256_LINUX}" >&2

  OUTPUT="${WORK_DIR}/ontographia.rb"
  write_formula
fi

echo "Cloning tap from ${TAP_URL}..." >&2
git clone "${TAP_URL}" tap

cd tap
git config user.email "github-actions[bot]@users.noreply.github.com"
git config user.name "github-actions[bot]"

# Idempotent: reuse the branch if a previous attempt left one.
if git ls-remote --exit-code --heads origin "${BRANCH}" >/dev/null 2>&1; then
  git fetch origin "${BRANCH}"
  git checkout -B "${BRANCH}" "origin/${BRANCH}"
else
  git checkout -B "${BRANCH}"
fi

mkdir -p Formula
cp "${OUTPUT}" Formula/ontographia.rb
git add Formula/ontographia.rb
if git diff --cached --quiet; then
  echo "Formula/ontographia.rb already up to date for ${TAG_NAME}." >&2
else
  git commit -m "ontographia ${TAG_NAME}"
  git push -u origin "${BRANCH}"
fi

# Open or reuse PR. If the app token cannot create PRs, the branch is still
# pushed — print the compare URL so a human can open it.
if gh pr list --repo edgesentry/homebrew-tap --head "${BRANCH}" --state open --json number --jq 'length' | grep -qx '0'; then
  if gh pr create --repo edgesentry/homebrew-tap \
    --base main \
    --head "${BRANCH}" \
    --title "ontographia ${TAG_NAME}" \
    --body "Update \`Formula/ontographia.rb\` for ontographia ${TAG_NAME}."; then
    :
  else
    echo "WARN: could not open PR automatically (app may lack pull_requests:write)." >&2
    echo "Branch pushed: ${BRANCH}" >&2
    echo "Open: https://github.com/edgesentry/homebrew-tap/compare/main...${BRANCH}?expand=1" >&2
    exit 1
  fi
else
  echo "PR for ${BRANCH} already open." >&2
  gh pr list --repo edgesentry/homebrew-tap --head "${BRANCH}" --state open >&2
fi
