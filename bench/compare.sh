#!/usr/bin/env bash
# Reproducible comparison of cp-rs against GNU cp.
#
# Usage:
#   cargo build --release
#   bench/compare.sh [runs=20] [large_MiB=1024] [small_files=20000] [deep_levels=200]
#
# Environment overrides:
#   NEW=/path/to/cp-rs   (default ./target/release/cp)
#   OLD=/path/to/gnu/cp  (default: the cp found in PATH)
#
# Method:
#   - GNU and cp-rs alternate on every run, and the order flips each round, so
#     thermal or cache drift does not favor one side.
#   - Only the cp invocation is timed. Destination cleanup happens before the clock
#     starts. Set SYNC=1 to also flush caches before each run (slow on large trees).
#   - Output is verified against the source on the first run of each workload,
#     outside the timed section.
#   - cp-rs runs with -q so the [OK] report is not part of the measurement.
#   - Reports median, min and max; with few runs, treat the spread as the result.
set -uo pipefail

NEW=${NEW:-./target/release/cp}
OLD=${OLD:-$(command -v cp || true)}
RUNS=${1:-20}
LARGE_MIB=${2:-1024}
SMALL_COUNT=${3:-20000}
DEEP_LEVELS=${4:-200}
FAILURES=0

for bin in "$NEW" "$OLD"; do
    if [ -z "$bin" ] || [ ! -x "$bin" ]; then
        echo "error: binary not found or not executable: '${bin:-<empty>}'" >&2
        echo "hint: run 'cargo build --release' or set NEW=/path/to/cp" >&2
        exit 1
    fi
done

WORK=$(mktemp -d)
cleanup() { rm -rf "$WORK"; }
trap cleanup EXIT

# Source plus destination for the large file, the small files and the tree, in KiB, plus slack.
need_kib=$(( LARGE_MIB * 1024 * 2 + SMALL_COUNT * 4 * 2 + DEEP_LEVELS * 2 + 1024 ))
# Last line of df output is the data row; the header varies between df implementations.
avail_kib=$(df -Pk "$WORK" | awk 'END{print $4}')
case "$avail_kib" in
    ''|*[!0-9]*)
        echo "warning: could not read free space with df; skipping the check" >&2
        avail_kib=$need_kib
        ;;
esac
if [ "$avail_kib" -lt "$need_kib" ]; then
    echo "error: need about $((need_kib / 1024)) MiB free, have $((avail_kib / 1024)) MiB" >&2
    exit 1
fi

echo "== gnu-cp: $OLD"
echo "== cp-rs:  $NEW"
echo "== runs: $RUNS | large: ${LARGE_MIB} MiB | small: ${SMALL_COUNT} x 4 KiB | deep: ${DEEP_LEVELS} levels"
echo "== preparing workloads in $WORK"

mkdir -p "$WORK/small"
for i in $(seq 1 "$SMALL_COUNT"); do head -c 4096 /dev/urandom > "$WORK/small/f$i"; done
head -c $((LARGE_MIB * 1024 * 1024)) /dev/urandom > "$WORK/large.bin"
p="$WORK/deep"
mkdir -p "$p"
for i in $(seq 1 "$DEEP_LEVELS"); do p="$p/d"; mkdir -p "$p"; head -c 1024 /dev/urandom > "$p/leaf"; done

# time_one LABEL WORKLOAD BIN SRC FLAGS...
# Copies SRC into a fresh $WORK/out and appends the elapsed milliseconds.
time_one() {
    local label=$1 workload=$2 bin=$3 src=$4
    shift 4
    local dest="$WORK/out" start end rc
    rm -rf "$dest"
    mkdir -p "$dest"
    # sync is opt-in: flushing every time is very slow on Android storage with many files.
    if [ "${SYNC:-0}" = 1 ]; then sync; fi
    start=$(date +%s%N)
    "$bin" "$@" "$src" "$dest"
    rc=$?
    end=$(date +%s%N)
    if [ "$rc" -ne 0 ]; then
        echo "$label $workload: FAILED (exit $rc)" >&2
        FAILURES=$((FAILURES + 1))
        return 1
    fi
    echo $(( (end - start) / 1000000 )) >> "$WORK/t-$label-$workload"
}

# verify LABEL WORKLOAD SRC NAME
verify() {
    local label=$1 workload=$2 src=$3 name=$4
    if ! diff -rq "$src" "$WORK/out/$name" >/dev/null 2>&1; then
        echo "$label $workload: output differs from source" >&2
        FAILURES=$((FAILURES + 1))
    fi
}

# bench WORKLOAD SRC NAME [RECURSIVE_FLAG]
bench() {
    local workload=$1 src=$2 name=$3 rec=${4:-}
    local r
    for r in $(seq 1 "$RUNS"); do
        echo "  $workload: run $r/$RUNS" >&2
        if [ $((r % 2)) -eq 1 ]; then
            time_one gnu-cp "$workload" "$OLD" "$src" $rec
            [ "$r" -eq 1 ] && verify gnu-cp "$workload" "$src" "$name"
            time_one cp-rs "$workload" "$NEW" "$src" $rec -q
            [ "$r" -eq 1 ] && verify cp-rs "$workload" "$src" "$name"
        else
            time_one cp-rs "$workload" "$NEW" "$src" $rec -q
            [ "$r" -eq 1 ] && verify cp-rs "$workload" "$src" "$name"
            time_one gnu-cp "$workload" "$OLD" "$src" $rec
            [ "$r" -eq 1 ] && verify gnu-cp "$workload" "$src" "$name"
        fi
    done
}

# summarize LABEL WORKLOAD
summarize() {
    local file="$WORK/t-$1-$2"
    if [ ! -s "$file" ]; then
        printf '  %-8s no data\n' "$1"
        return
    fi
    sort -n "$file" | awk -v label="$1" '
        { a[NR] = $1 }
        END {
            if (NR % 2) med = a[(NR + 1) / 2];
            else med = (a[NR / 2] + a[NR / 2 + 1]) / 2;
            printf "  %-8s median %8.1f ms   min %6d   max %6d   n=%d\n", label, med, a[1], a[NR], NR
        }'
}

report() {
    echo "== $1"
    summarize gnu-cp "$2"
    summarize cp-rs "$2"
}

echo "== running small files"
bench small "$WORK/small" small -r
report "small files ($SMALL_COUNT x 4 KiB)" small

if command -v strace >/dev/null 2>&1; then
    echo "== syscall counts (one run, small files)"
    rm -rf "$WORK/out"; mkdir -p "$WORK/out"
    strace -c -f -o "$WORK/strace-gnu.txt" "$OLD" -r "$WORK/small" "$WORK/out" 2>/dev/null
    rm -rf "$WORK/out"; mkdir -p "$WORK/out"
    strace -c -f -o "$WORK/strace-cp-rs.txt" "$NEW" -r -q "$WORK/small" "$WORK/out" 2>/dev/null
    echo "  gnu-cp:"; tail -1 "$WORK/strace-gnu.txt" | sed 's/^/    /'
    echo "  cp-rs:";  tail -1 "$WORK/strace-cp-rs.txt" | sed 's/^/    /'
fi

echo "== running large file"
bench large "$WORK/large.bin" large.bin
report "large file (${LARGE_MIB} MiB)" large

echo "== running deep tree"
bench deep "$WORK/deep" deep -r
report "deep tree ($DEEP_LEVELS levels)" deep

if [ "$FAILURES" -gt 0 ]; then
    echo "== finished with $FAILURES failure(s); results above are not reliable" >&2
    exit 1
fi
echo "== done"
