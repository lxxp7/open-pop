#!/usr/bin/env bash
# Prepares (and, on request, publishes) the GitHub release of the Rust binaries.
#
#   scripts/make-release.sh                     builds everything, prepares ./release-<tag>/
#   scripts/make-release.sh --out DIR           output folder
#   scripts/make-release.sh --only BIN ...      only builds/bundles these binaries
#   scripts/make-release.sh --skip-build        reuses target/release (already built)
#   scripts/make-release.sh --publish           creates the release with "gh release create"
#   scripts/make-release.sh --help
#
# Without --publish the script stops after preparing the folder: nothing is
# sent to GitHub. The tag is "v<content of VERSION>" (VERSION at the root).
#
# Release content (read by "cosmic-pop-manager"):
#   <binary>-x86_64    one asset per binary declared in manifest.json
#                      (main binary + extra_bins of each "rust" block)
#   VERSIONS           "<binary> <version>": the Cargo.toml version it comes from
#   SHA256SUMS         sha256sum format, covers all the other assets, VERSIONS included
#
# Clients reject any file whose checksum differs: do not modify anything in the
# folder after SHA256SUMS is generated. Publishing requires a clean tree and an
# already pushed commit (the release points to it).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_SLUG="OWNER/open-pop"
ARCH="x86_64"

say()  { printf '==> %s\n' "$*"; }
warn() { printf '!! %s\n' "$*" >&2; }
die()  { warn "$*"; exit 1; }

out="" ; publish=no ; build=yes ; only=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --out)        [[ $# -ge 2 ]] || die "--out expects a folder"; out="$2"; shift ;;
    --only)       [[ $# -ge 2 ]] || die "--only expects a binary name"; only+=("$2"); shift ;;
    --skip-build) build=no ;;
    --publish)    publish=yes ;;
    --help|-h)    sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
    *)            die "unknown argument: $1 (see --help)" ;;
  esac
  shift
done

[[ "$(uname -m)" == "$ARCH" ]] || die "this script produces $ARCH binaries (machine: $(uname -m))"
command -v python3 >/dev/null 2>&1 || die "python3 is required (manifest reading)"
[[ -f "$ROOT/VERSION" ]] || die "$ROOT/VERSION not found"
version="$(tr -d '[:space:]' < "$ROOT/VERSION")"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "VERSION must be X.Y.Z (read: "$version")"
tag="v$version"
out="${out:-$ROOT/release-$tag}"

# "binary<TAB>cargo package<TAB>version" for each binary of the manifest.
plan="$(python3 - "$ROOT" <<'PY'
import json, os, re, sys
root = sys.argv[1]
manifest = json.load(open(os.path.join(root, "manifest.json"), encoding="utf-8"))
wanted = []
for tool in manifest["tools"]:
    rust = tool.get("rust")
    if rust:
        wanted += [rust["bin"]] + rust.get("extra_bins", [])
owners = {}
crates = os.path.join(root, "crates")
for name in sorted(os.listdir(crates)):
    path = os.path.join(crates, name, "Cargo.toml")
    if not os.path.isfile(path):
        continue
    text = open(path, encoding="utf-8").read()
    section, pkg, ver, bins = None, None, None, []
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].strip()
        if line.startswith("["):
            section = line
            continue
        m = re.match(r'^(\w+)\s*=\s*"([^"]*)"$', line)
        if not m:
            continue
        if section == "[package]" and m.group(1) == "name":
            pkg = m.group(2)
        elif section == "[package]" and m.group(1) == "version":
            ver = m.group(2)
        elif section == "[[bin]]" and m.group(1) == "name":
            bins.append(m.group(2))
    for b in bins:
        owners[b] = (pkg, ver)
for b in wanted:
    if b not in owners or not owners[b][1]:
        sys.exit("binary %s without a crate or without an explicit version" % b)
    print("%s\t%s\t%s" % (b, owners[b][0], owners[b][1]))
PY
)"
[[ -n "$plan" ]] || die "no binary in manifest.json"

bins=() ; pkgs=() ; vers=()
while IFS=$'\t' read -r b p v; do
  if [[ ${#only[@]} -gt 0 ]]; then
    keep=no; for o in "${only[@]}"; do [[ "$o" == "$b" ]] && keep=yes; done
    [[ "$keep" == yes ]] || continue
  fi
  bins+=("$b"); pkgs+=("$p"); vers+=("$v")
done <<< "$plan"
[[ ${#bins[@]} -gt 0 ]] || die "no binary matches --only"
for o in "${only[@]}"; do
  found=no; for b in "${bins[@]}"; do [[ "$b" == "$o" ]] && found=yes; done
  [[ "$found" == yes ]] || die "--only $o: binary unknown to the manifest"
done

if [[ "$build" == yes ]]; then
  say "Building (cargo build --release --locked) ${#bins[@]} binary(ies)..."
  pkg_args=()
  for p in $(printf '%s\n' "${pkgs[@]}" | sort -u); do pkg_args+=(-p "$p"); done
  ( cd "$ROOT" && cargo build --release --locked "${pkg_args[@]}" )
fi

[[ ! -e "$out" ]] || die "$out already exists: choose another folder (--out) or delete it"
mkdir -p "$out"
: > "$out/VERSIONS"
for i in "${!bins[@]}"; do
  src="$ROOT/target/release/${bins[$i]}"
  [[ -x "$src" ]] || die "$src not found (build without --skip-build)"
  install -m 0755 "$src" "$out/${bins[$i]}-$ARCH"
  printf '%s %s\n' "${bins[$i]}" "${vers[$i]}" >> "$out/VERSIONS"
  say "${bins[$i]} ${vers[$i]}"
done
( cd "$out" && sha256sum -- *-"$ARCH" VERSIONS > SHA256SUMS )
( cd "$out" && sha256sum --check --quiet SHA256SUMS ) || die "SHA256SUMS does not verify the folder"

say "Release $tag ready in $out"
( cd "$out" && ls -l )
echo "   Expected tag: $tag"

if [[ "$publish" != yes ]]; then
  echo "   Nothing was published. To publish: $0 --publish   (or, by hand:"
  echo "   gh release create $tag $out/* --repo $REPO_SLUG --title \"Pop!_OS tools $tag\")"
  exit 0
fi

[[ ${#only[@]} -eq 0 ]] || die "--publish refuses --only: a release must contain all the binaries"
command -v gh >/dev/null 2>&1 || die "gh is required to publish"
gh auth status >/dev/null 2>&1 || die "gh is not authenticated (gh auth login)"
[[ -z "$(git -C "$ROOT" status --porcelain)" ]] || die "working tree not clean: commit first"
head="$(git -C "$ROOT" rev-parse HEAD)"
[[ -n "$(git -C "$ROOT" branch -r --contains "$head")" ]] || die "commit $head is not pushed: git push first"
say "Creating release $tag on $REPO_SLUG (commit ${head:0:12})..."
gh release create "$tag" "$out"/* --repo "$REPO_SLUG" --target "$head" \
  --title "Pop!_OS tools $tag" \
  --notes "Rust binaries ($ARCH) of the Pop!_OS / COSMIC tools. Installed and verified by cosmic-pop-manager (SHA-256 checksum of each file in SHA256SUMS)."
say "Published."
