#!/usr/bin/env bash
#
# Build livemix for Windows on the libvirt win guest, over ssh.
#
# # Why the working tree is copied rather than built where it is mounted
#
# The guest has ~/repo as Z:, so building in place would be free and always in
# sync. It does not work: `rust-embed`'s derive canonicalizes the folder it is
# given, and Windows answers os error 1005 — "the volume does not contain a
# recognized file system" — for anything on that mount. So `#[derive(RustEmbed)]`
# on `db::Migrations` panics and livemix does not compile at all. Nothing about
# that is livemix's to fix, and no drive letter or junction changes which volume
# the path ends on.
#
# So the tree is mirrored onto the guest's own disk first, which robocopy does in
# about ten seconds cold and a fraction of that afterwards. It also keeps every
# generated file a Windows build writes — trunk's `dist`, the `.scss` name lists
# — on the guest instead of in the Linux checkout.
#
# The target directory is on E: rather than C: because C: has about two gigabytes
# free and a debug build of this workspace is larger than that.
#
# No vcvars: rustc and the `cc` crate find the MSVC toolchain through vswhere on
# their own, and a probe link on this guest confirms it. If a build ever fails
# looking for `link.exe` or `cl.exe`, that is the assumption to revisit.

set -euo pipefail

host=${WIN_HOST:-win11}
mount=${WIN_MOUNT:-'Z:\livemix'}
src=${WIN_SRC:-'E:\build\livemix-src'}
target=${WIN_TARGET:-'E:\build\livemix-target'}

action=build
profile=()
bundle=false
sync=true
clean=false
dry_run=false
passthrough=()

usage() {
    cat <<'EOF'
usage: win-build.sh [options] [-- extra cargo args]

Mirrors the working tree onto the win guest and builds it for Windows there.
Cargo output streams back here and the exit status is cargo's.

  -c, --check      cargo check over the workspace instead of building
  -t, --test       cargo test instead of building (e2e excluded: it wants a browser)
  -w, --wasm       cargo check the frontend for wasm32 instead of building
  -r, --release    release profile
  -b, --bundle     trunk build first, and build livemix with --features bundle
  -S, --no-sync    build what is already on the guest, without mirroring first
      --clean      delete the guest's target directory before building
  -n, --dry-run    print the PowerShell that would run, and stop
  -h, --help       this

environment:
  WIN_HOST    ssh host                  (default: win)
  WIN_MOUNT   the tree as the guest sees it   (default: Z:\livemix)
  WIN_SRC     where it is mirrored to   (default: E:\build\livemix-src)
  WIN_TARGET  CARGO_TARGET_DIR          (default: E:\build\livemix-target)

examples:
  ./win-build.sh                     # debug livemix.exe
  ./win-build.sh -r -b               # the shippable binary, frontend and all
  ./win-build.sh -c                  # does the Windows side still compile
  ./win-build.sh -S -t -- --lib      # rerun tests without re-mirroring

The binary lands on the guest, at E:\build\livemix-target\{debug,release}\livemix.exe.
EOF
}

while [[ $# -gt 0 ]]; do
    case $1 in
        -c|--check) action=check ;;
        -t|--test) action=test ;;
        -w|--wasm) action=wasm ;;
        -r|--release) profile=(--release) ;;
        -b|--bundle) bundle=true ;;
        -S|--no-sync) sync=false ;;
        --clean) clean=true ;;
        -n|--dry-run) dry_run=true ;;
        -h|--help) usage; exit 0 ;;
        --) shift; passthrough=("$@"); break ;;
        *) echo "win-build.sh: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

# Cargo only colours a terminal, and ssh gives it a pipe. Ask for it explicitly
# when there is one at this end to draw into.
color=()
if [[ -t 1 ]]; then
    color=(--color=always)
fi

# The frontend is embedded from `crates/web/dist` by a path fixed in an
# attribute, so a bundled build has to have trunk write it there first.
features=()
if [[ $bundle == true ]]; then
    features=(--features bundle)
fi

# Everything a PowerShell line is built from goes through here: single quotes,
# with an embedded one doubled, which is the whole of PowerShell's literal
# quoting rule.
ps_quote() {
    local arg=$1
    printf "'%s'" "${arg//\'/\'\'}"
}

lines=()

say() {
    lines+=("Write-Output $(ps_quote "== $*")")
}

# A command and a guard, because `$ErrorActionPreference` says nothing about what
# a native program exits with — cargo failing has to be read out of
# `$LASTEXITCODE` and stopped on by hand.
step() {
    local out=""
    local arg

    for arg in "$@"; do
        out+=" $(ps_quote "$arg")"
    done

    # `Write-Output`, never `Write-Host`: with no console at the far end of an
    # ssh pipe, PowerShell serializes its information and error streams as CLIXML
    # and the transcript arrives as a page of XML. Only stdout and a native
    # program's own stderr cross unmangled.
    say "$@"
    # `&` because the first token is a quoted string, which PowerShell would
    # otherwise echo rather than run.
    lines+=("&${out}")
    lines+=('if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }')
}

case $action in
    build) cargo=(cargo build "${color[@]}" "${profile[@]}" -p livemix "${features[@]}") ;;
    # `web` is compiled for wasm32 by trunk and `e2e` drives a real Firefox;
    # neither is what a native check is asking about.
    check) cargo=(cargo check "${color[@]}" "${profile[@]}" --workspace --all-targets --exclude web --exclude e2e) ;;
    test) cargo=(cargo test "${color[@]}" "${profile[@]}" --workspace --exclude e2e) ;;
    wasm) cargo=(cargo check "${color[@]}" "${profile[@]}" -p web --target wasm32-unknown-unknown) ;;
esac

if [[ $sync == true ]]; then
    lines+=("if (-not (Test-Path $(ps_quote "$mount"))) {")
    lines+=("    Write-Output $(ps_quote "== no tree at $mount; is the share mounted?")")
    lines+=('    exit 1')
    lines+=('}')

    say "mirroring $mount to $src"

    # `/XD target .git .jj` — the Linux `target/` is sixteen gigabytes of the
    # wrong platform's objects and the histories are not something a compiler
    # reads. `dist` is excluded so a `trunk build` done on the guest survives the
    # next mirror rather than being deleted by `/MIR` for not existing here.
    #
    # robocopy answers a bitfield, not a status: under 8 is some flavour of
    # "copied something", 8 and up is a real failure. `$LASTEXITCODE` is cleared
    # afterwards so the guard `step` writes reads the compiler's answer and not
    # this one.
    lines+=("robocopy $(ps_quote "$mount") $(ps_quote "$src") /MIR /MT:8 /NFL /NDL /NJH /NJS /NP /R:1 /W:1 /XD target .git .jj dist /XF livemix.db | Out-Null")
    lines+=('if ($LASTEXITCODE -ge 8) { Write-Output "== robocopy failed ($LASTEXITCODE)"; exit $LASTEXITCODE }')
    lines+=('$LASTEXITCODE = 0')
fi

lines+=("if (-not (Test-Path $(ps_quote "$src"))) {")
lines+=("    Write-Output $(ps_quote "== nothing at $src; drop --no-sync to put it there")")
lines+=('    exit 1')
lines+=('}')
lines+=("Set-Location $(ps_quote "$src")")

if [[ $clean == true ]]; then
    say "removing $target"
    lines+=("if (Test-Path $(ps_quote "$target")) { Remove-Item -Recurse -Force $(ps_quote "$target") }")
fi

if [[ $bundle == true && $action != wasm ]]; then
    step trunk build "${profile[@]}"
fi

step "${cargo[@]}" "${passthrough[@]}"

# `exit` rather than falling off the end: PowerShell's own exit code is not the
# last program's, and ssh reports PowerShell's.
script=$(cat <<EOF
\$ErrorActionPreference = 'Continue'
# Progress records are CLIXML on the way out too, and PowerShell draws one just
# for loading its own modules.
\$ProgressPreference = 'SilentlyContinue'
\$env:CARGO_TERM_PROGRESS_WHEN = 'never'
\$env:CARGO_TARGET_DIR = $(ps_quote "$target")
New-Item -ItemType Directory -Force -Path \$env:CARGO_TARGET_DIR | Out-Null
$(printf '%s\n' "${lines[@]}")
exit 0
EOF
)

if [[ $dry_run == true ]]; then
    printf '%s\n' "$script"
    exit 0
fi

echo "-> $host:$src (target $target)" >&2

# -EncodedCommand rather than a quoted one-liner: the guest's login shell is
# PowerShell, so a command line crosses two levels of quoting before it is read,
# and UTF-16LE base64 crosses neither. It is also why the script above can hold
# whatever it likes without being escaped for the trip.
encoded=$(printf '%s' "$script" | iconv -f UTF-8 -t UTF-16LE | base64 -w0)

exec ssh "$host" "powershell -NoProfile -NonInteractive -EncodedCommand '$encoded'"
