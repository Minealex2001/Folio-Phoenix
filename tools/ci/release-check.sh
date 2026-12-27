#!/usr/bin/env bash
# A rehearsal of publishing (publish.sh, update-index.sh, the signature of the page, any-cpu.sh) against a GitHub of paper: a
# folder. Release only runs these on master, when it is already late; this runs in every CI. `tools/ci/release-check.sh`, from
# the root, on Linux. It touches nothing of the repository nor of GitHub.
set -euo pipefail
root=$(pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
fail() { echo "::error::release-check: $1"; [ ! -f "$T/out" ] || tail -n 15 "$T/out"; exit 1; }
g() { git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false "$@"; }

cargo build --locked -q -p folio-sign
SIGN="${CARGO_TARGET_DIR:-$root/target}/debug/folio-sign"
"$SIGN" keygen --secret-out "$T/key" > /dev/null
KEY=$(cat "$T/key")

# --- gh and cargo of paper. Like the real gh, `api` writes GitHub's error where the answer would go.
mkdir -p "$T/bin" "$T/gh"
cat > "$T/bin/gh" <<'E'
#!/usr/bin/env python3
import fnmatch, glob, os, shutil, sys
a, R = sys.argv[1:], os.environ["PAPER"]
def files(x): return [f for f in x if os.path.isfile(f)]
def name(p): return os.path.basename(p)
if a[0] == "api":
    ref = a[1].split("/")[-1]
    if not os.path.exists(f"{R}/{ref}/.sha"):
        print('{"message":"No commit found for SHA: %s","status":"422"}' % ref, end=""); sys.exit(1)
    print(open(f"{R}/{ref}/.sha").read())
    sys.exit(0)
what, d = a[1], f"{R}/{a[2]}"
if what == "create":
    if os.path.exists(d): sys.exit("a release with the same tag name already exists")
    os.makedirs(d)
    for f in files(x for x in a[3:] if x.startswith("dist/")): shutil.copy(f, d)
    open(d + "/.sha", "w").write(a[a.index("--target") + 1])
    if "--notes-file" in a: shutil.copy(a[a.index("--notes-file") + 1], d + "/.notes")
elif not os.path.exists(d): sys.exit("release not found")
elif what == "delete": shutil.rmtree(d)
elif what == "view":
    if "body" in a: print(open(d + "/.notes").read())
elif what == "download":
    o = a[a.index("-D") + 1]
    m = [f for f in glob.glob(d + "/*") if "-p" not in a or fnmatch.fnmatch(name(f), a[a.index("-p") + 1])]
    if not m: sys.exit("no assets match the file pattern")
    for f in m:
        if not os.path.exists(f"{o}/{name(f)}"): shutil.copy(f, o)
elif what == "upload":
    for f in files(a[3:]): shutil.copy(f, d)
else: sys.exit("gh of paper: what is " + " ".join(a))
E
printf '#!/bin/sh\nmkdir -p target/release && cp "%s" target/release/folio-sign\n' "$SIGN" > "$T/bin/cargo"
chmod +x "$T/bin/gh" "$T/bin/cargo"

# --- a repository of paper, with these scripts
git init -q --bare "$T/origin.git"
git init -q "$T/r"
cd "$T/r"
git checkout -q -b master
mkdir -p tools/ci .github/workflows
cp "$root"/tools/ci/*.sh tools/ci/
printf 'version = "9.9.9"\n' > Cargo.toml
echo one > .github/workflows/release.yml
git remote add origin "$T/origin.git"
commit() { git add tools Cargo.toml .github; g commit -q --allow-empty -m "$1"; git push -q origin HEAD:master; }
commit "The first"

B=""
publish() { # channel, version, systems, files of dist…
  local ch=$1 ver=$2 sys=$3; shift 3
  rm -rf dist index; mkdir dist
  for f in "$@"; do echo "$f of $ver" > "dist/$f"; done
  PAPER="$T/gh" RUNNER_TEMP="$T" PATH="$T/bin:$PATH" CHANNEL=$ch BASE=$B NIGHTLY_VERSION=$ver SISTEMAS=$sys ANDROID_SIGNED=true GH_TOKEN=x \
    GITHUB_REPOSITORY=a/b GITHUB_SHA=$(git rev-parse HEAD) FOLIO_UPDATE_SIGNING_KEY=$KEY bash tools/ci/publish.sh > "$T/out" 2>&1
}
whole() { # channel, version: the five, one after another, as release.yml does
  local all="windows macos linux android web cloud"
  publish "$1" "$2" "$all" "$B-windows-x64-setup.exe" || fail "$1: windows"
  publish "$1" "$2" "$all" "$B-linux-x86_64.AppImage" || fail "$1: linux"
  publish "$1" "$2" "$all" "$B-android-arm64.apk" || fail "$1: android"
  publish "$1" "$2" "$all" folio-cloud-linux-amd64.tar.gz folio-cloud-linux-arm64.tar.gz folio-cloud-windows-x64.zip folio-cloud-docker-amd64.tar || fail "$1: the server"
  publish "$1" "$2" "$all" "$B-macos-arm64.dmg" "$B-macos-arm64.app.zip" || fail "$1: macos"
}
has() { for f in "${@:2}"; do [ -f "$T/gh/$1/$f" ] || fail "$1 has no $f"; done; }
index() { # list, version, platforms
  python3 - "$T/gh/update-index/$1" "$2" "${@:3}" <<'E' || fail "the index $1"
import base64, json, sys
e = json.load(open(sys.argv[1]))
body = next(json.loads(base64.b64decode(v)) for k, v in e.items() if k not in ("format", "key", "signature"))
assert body["version"] == sys.argv[2] and sorted(body["assets"]) == sorted(sys.argv[3:]), body
E
}
check() { # tag, channel, version
  has "$1" "$B-windows-x64-setup.exe" "$B-linux-x86_64.AppImage" "$B-android-arm64.apk" "$B-macos-arm64.dmg" folio-cloud-windows-x64.zip SHA256SUMS
  (cd "$T/gh/$1" && sha256sum --quiet -c SHA256SUMS) || fail "$1: the sums"
  index "folio-update-$2.json" "$3" windows-x86_64 linux-x86_64 macos-aarch64 android-aarch64
  index "folio-cloud-update-$2.json" "$3" cloud-linux-x86_64 cloud-linux-aarch64 cloud-windows-x86_64
}

B=Folio-Nightly-1; whole nightly 9.9.9-nightly.1; check nightly nightly 9.9.9-nightly.1
echo "ok: a nightly when there is none"
commit "The second"
B=Folio-Nightly-2; whole nightly 9.9.9-nightly.2; check nightly nightly 9.9.9-nightly.2
[ ! -e "$T/gh/nightly/Folio-Nightly-1-linux-x86_64.AppImage" ] || fail "files of the nightly before"
grep -q "The second" "$T/gh/nightly/.notes" || fail "the notes do not say what changed"
echo "ok: a nightly over another"
commit "The third"
B=Folio-Nightly-3; publish nightly 9.9.9-nightly.3 linux "$B-linux-x86_64.AppImage" || fail "only linux"
has nightly "$B-linux-x86_64.AppImage" Folio-Nightly-2-windows-x64-setup.exe folio-cloud-windows-x64.zip
echo "ok: only one system keeps the others"
B=Folio-9; whole beta 9.9.9; check v9.9.9-beta beta 9.9.9
B=Folio-9; whole stable 9.9.9; check v9.9.9 stable 9.9.9
echo "ok: beta and stable"

commit "The fourth"
git clone -q "$T/origin.git" "$T/other" -b master
(cd "$T/other"; echo two > .github/workflows/release.yml; g commit -qam "Another workflow"; git push -q origin HEAD:master)
B=Folio-Nightly-4
if publish nightly 9.9.9-nightly.4 linux "$B-linux-x86_64.AppImage"; then fail "GitHub would have refused it: master has other workflows"; fi
has nightly Folio-Nightly-3-linux-x86_64.AppImage
echo "ok: what cannot be published deletes nothing"
cd "$root"

# --- the page: what tools/web/build.sh leaves for the site, with what Android reads
mkdir -p "$T/page/.well-known" "$T/page/snippets/a"
for f in index.html _headers .well-known/assetlinks.json snippets/a/b.js; do echo "$f" > "$T/page/$f"; done
"$SIGN" web --channel nightly --version 9.9.9-nightly.1+abcdef0 --secret-file "$T/key" "$T/page" > "$T/out" 2>&1 || fail "the page is not signed"
echo "ok: the page is signed"

# --- whisper.cpp, with the folders of cargo before and after Rust 1.101
for d in whisper-rs-sys-ab whisper-rs-sys/ab; do
  c="$T/w/release/build/$d/out/build"; v="$c/ggml/src/ggml-vulkan/vulkan-shaders-gen-prefix/src/vulkan-shaders-gen-build"
  mkdir -p "$v"; echo 'CMAKE_BUILD_TYPE:STRING=Release' > "$v/CMakeCache.txt" # the shaders' program, on Linux
  echo 'GGML_NATIVE:BOOL=OFF' > "$c/CMakeCache.txt"; tools/ci/any-cpu.sh "$T/w" > "$T/out" || fail "any-cpu.sh, $d"
  echo 'GGML_NATIVE:BOOL=ON' > "$c/CMakeCache.txt"; if tools/ci/any-cpu.sh "$T/w" > "$T/out"; then fail "any-cpu.sh takes what is of one processor"; fi
  rm -r "$T/w"
done
echo "ok: any-cpu.sh"

# --- what Play Protect blocks (android-signed.sh looks at the finished APK)
if grep -nE 'RECEIVE_SMS|READ_SMS|BIND_NOTIFICATION_LISTENER_SERVICE|BIND_ACCESSIBILITY_SERVICE' android/app/src/main/AndroidManifest.xml; then
  fail "Play Protect would block the APK (docs/FOLIO_MOVIL.md)"
fi
echo "ok: the manifest of Android"
