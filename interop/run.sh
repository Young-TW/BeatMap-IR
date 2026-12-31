#!/usr/bin/env bash
# Checks BMIR output with the code of the real games.
#
#   interop/run.sh [overkey] [quaver] [osu]     compare the fixtures
#   UPDATE=1 interop/run.sh ...                 rewrite interop/expected
#   CORPUS=DIR interop/run.sh ...               also compare real maps before and
#                                               after a round trip through BMIR
#
# Build output goes to WORK (default: target/interop). OVERKEY may point to a
# local OverKey checkout; only its committed files are used. The Python example
# needs uv.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
WORK=${WORK:-$ROOT/target/interop}
OVERKEY_REF=${OVERKEY_REF:-HEAD}
QUAVER_REF=${QUAVER_REF:-da97eba4b4ab566a4234b6c81aa2d39613dc1d6d}
OSU_VERSION=${OSU_VERSION:-2026.1204.0}
GAMES=("$@")
[ ${#GAMES[@]} -gt 0 ] || GAMES=(overkey quaver osu)
mkdir -p "$WORK"

cargo build --quiet --release -p bmir-cli
BMIR=${CARGO_TARGET_DIR:-$ROOT/target}/release/bmir
failed=0

build() { # project output options...
    dotnet build "$1" -c Release -o "$2" -v quiet "${@:3}" >"$WORK/build.log" ||
        { cat "$WORK/build.log"; exit 1; }
}

has() { [[ " ${GAMES[*]} " == *" $1 "* ]]; }

if has overkey; then
    rm -rf "$WORK/overkey-src" && mkdir "$WORK/overkey-src"
    if [ -n "${OVERKEY:-}" ]; then
        # Only committed files from a local checkout, never uncommitted changes.
        # Not a pipe: tar may stop reading early, which would fail with pipefail.
        git -C "$OVERKEY" archive -o "$WORK/overkey.tar" "$OVERKEY_REF" include src
        tar xf "$WORK/overkey.tar" -C "$WORK/overkey-src"
    else
        curl -fsSL "https://github.com/Young-TW/OverKey/archive/$OVERKEY_REF.tar.gz" \
            -o "$WORK/overkey.tar.gz"
        tar xzf "$WORK/overkey.tar.gz" -C "$WORK/overkey-src" --strip-components=1
    fi
    c++ -std=c++20 -O1 -I"$WORK/overkey-src/include" interop/overkey/main.cpp \
        "$WORK"/overkey-src/src/{map,scroll,play,hitsounds}.cpp -o "$WORK/overkey-dump"
fi
if has quaver; then
    rm -rf "$WORK/Quaver.API" && mkdir "$WORK/Quaver.API"
    curl -fsSL "https://github.com/Quaver/Quaver.API/archive/$QUAVER_REF.tar.gz" \
        -o "$WORK/quaver.tar.gz"
    tar xzf "$WORK/quaver.tar.gz" -C "$WORK/Quaver.API" --strip-components=1
    build "$WORK/Quaver.API/Quaver.API" "$WORK/quaver-api"
    build interop/quaver "$WORK/quaver" -p:QuaverApi="$WORK/quaver-api"
fi
if has osu; then
    build interop/osu "$WORK/osu" -p:OsuVersion="$OSU_VERSION"
fi

dump() { # game file...
    case $1 in
    overkey) "$WORK/overkey-dump" "${@:2}" ;;
    quaver) "$WORK/quaver/quaver" "${@:2}" ;;
    osu) "$WORK/osu/osu" "${@:2}" 2>/dev/null | grep -v '^\[' ;;
    esac
}

# Compare what the game read with the reviewed text.
compare() { # name actual
    if [ -n "${UPDATE:-}" ]; then
        mkdir -p interop/expected
        cp "$2" "interop/expected/$1.txt"
    fi
    if diff -u "interop/expected/$1.txt" "$2"; then
        echo "ok $1"
    else
        failed=1
    fi
}

# Build the Python example once and compare one of its outputs.
check_python() { # game target archive-extension
    [ -d "$WORK/python" ] ||
        uv run --quiet --project python python python/examples/demo.py "$WORK/python" >/dev/null
    rm -rf "$WORK/case" && mkdir "$WORK/case"
    unzip -q "$WORK/python/$2.$3" -d "$WORK/case/out"
    dump "$1" "$WORK"/case/out/*.{osu,qua} >"$WORK/case/actual" 2>&1 || true
    compare "$2-python" "$WORK/case/actual"
}

# Compile one fixture and compare what the game reads with the reviewed text.
check() { # game target fixture options...
    local game=$1 target=$2 fixture=$3 name
    name=$target-$(basename "$fixture" .bmir)
    rm -rf "$WORK/case" && mkdir "$WORK/case"
    cp "$fixture" "$WORK/case/chart.bmir"
    grep -o '"path": *"[^"]*"' "$fixture" | sed 's/.*"\([^"]*\)"$/\1/' | while read -r asset; do
        mkdir -p "$WORK/case/$(dirname "$asset")"
        echo "$asset" >"$WORK/case/$asset"
    done
    "$BMIR" compile "$WORK/case/chart.bmir" --target "$target" -o "$WORK/case/out" "${@:4}" \
        >/dev/null 2>"$WORK/case/log" || { cat "$WORK/case/log"; failed=1; return; }
    dump "$game" "$WORK"/case/out/*.{osu,qua} >"$WORK/case/actual" 2>&1 || true
    compare "$name" "$WORK/case/actual"
}

shopt -s nullglob
valid=fixtures/core/valid
rm -rf "$WORK/python"
loss=(--allow-loss drop-mines --allow-loss drop-scroll)
if has overkey; then
    check overkey overkey-osu-v1 $valid/complete.bmir "${loss[@]}"
    check overkey overkey-osu-v1 $valid/overkey/7k_roundtrip.bmir
    check overkey overkey-osu-v1 interop/fixtures/sounds.bmir
    check overkey overkey-qua-v1 interop/fixtures/sounds.bmir
    check overkey overkey-qua-v1 interop/fixtures/reverse.bmir
    check overkey overkey-qua-v1 $valid/features.bmir --allow-loss drop-mines
    check_python overkey overkey-qua-v1 qp
    # The capability tables must match what the game accepts.
    for target in overkey-osu-v1 overkey-qua-v1; do
        ours=$("$BMIR" targets --json | python3 -c '
import json, sys
target = next(t for t in json.load(sys.stdin)["targets"] if t["id"] == sys.argv[1])
keys = target["key_count"]
print("supported keys", *range(keys["min"], keys["max"] + 1))' "$target")
        theirs=$(dump overkey)
        [ "$ours" = "$theirs" ] && echo "ok $target $ours" ||
            { echo "$target: BMIR has \"$ours\", OverKey has \"$theirs\""; failed=1; }
    done
fi
if has quaver; then
    check quaver quaver-v1 $valid/complete.bmir
    check quaver quaver-v1 $valid/features.bmir
    check_python quaver quaver-v1 qp
fi
if has osu; then
    check osu osu-mania-v14 $valid/complete.bmir "${loss[@]}"
    check osu osu-mania-v14 $valid/features.bmir "${loss[@]}"
    check osu osu-mania-dual-v14 interop/fixtures/dual.bmir
    check_python osu osu-mania-v14 osz
fi

# Real maps: the game must read the same thing before and after BMIR.
corpus() { # game target extension
    local count=0 changed=0 skipped=0 map
    while IFS= read -r -d '' map; do
        rm -rf "$WORK/case"
        if ! "$BMIR" compile "$map" --target "$2" --repair -o "$WORK/case" >/dev/null 2>"$WORK/log"; then
            grep -q E_IMPORT_MODE "$WORK/log" && { skipped=$((skipped + 1)); continue; }
            echo "$map: $(head -1 "$WORK/log")"
            changed=$((changed + 1))
            continue
        fi
        dump "$1" "$map" >"$WORK/before"
        dump "$1" "$WORK"/case/*."$3" >"$WORK/after"
        count=$((count + 1))
        if ! python3 interop/same.py "$WORK/before" "$WORK/after" >"$WORK/diff"; then
            changed=$((changed + 1))
            echo "$map: $(grep -c '^<' "$WORK/diff") lines differ"
            head -"${SHOW:-4}" "$WORK/diff"
        fi
    done < <(find "$CORPUS" -name "*.$3" -print0)
    echo "corpus $2: $count maps, $changed changed, $skipped other game modes"
    [ $changed -eq 0 ] || failed=1
}
if [ -n "${CORPUS:-}" ]; then
    ! has overkey || corpus overkey overkey-osu-v1 osu
    ! has quaver || corpus quaver quaver-v1 qua
    ! has osu || corpus osu osu-mania-v14 osu
fi
exit $failed
