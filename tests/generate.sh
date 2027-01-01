#!/bin/sh
# Runs from cli.sh's scratch directory, which holds 'clear track.m4a', track.stems and 'engine'.
set -eu

cli=$1
test_dir=$2
export ENGINE_DJ_APP_PATH="$PWD/engine"

cp 'clear track.m4a' prepared.m4a
AGENT=1 "$cli" generate prepared.m4a --dry-run > generate.out
printf '%s\n' 'dry_run: generate prepared.m4a -> prepared.stems (model: , bitrate: 640k)' | cmp - generate.out
AGENT=0 "$cli" generate absent/song.mp3 -m net.onnx -b 1k --quiet --dry-run > generate.out
cmp - generate.out <<'PLAN'
Dry run - Steps to generate absent/song.stems from absent/song.mp3:
  1. ONNX Model Inference (net.onnx)
  2. Encode 8-channel AAC-LC audio (bitrate: 1k, matching source fidelity)
  3. AES-128-ECB sample encryption with PKCS#7 padding
  4. Build MP4 container with stbl sample tables to absent/song.stems
PLAN
test ! -e prepared.stems

# Generation encrypts the prepared audio and nothing else, whatever the bitrate says.
AGENT=1 "$cli" generate prepared.m4a --verbose -b 1k > generate.out
cmp prepared.stems track.stems
cmp - generate.out <<PLAN
INFO: Generating Engine DJ stems file prepared.stems from prepared.m4a...
Generating Engine DJ .stems file: prepared.m4a -> prepared.stems
Target Audio Quality / Bitrate: 1k (8-channel AAC-LC)
Reading input: prepared.m4a ($(wc -c < prepared.m4a | tr -d ' ') bytes)
$(rg '^Sample table: ' generate.out)
$(rg '^Added [0-9]+ bytes of PKCS#7 padding$' generate.out)
Wrote encrypted output: prepared.stems ($(wc -c < prepared.stems | tr -d ' ') bytes)
Successfully generated Engine DJ .stems file at prepared.stems
OK: Successfully generated prepared.stems
PLAN

# Fails with the given last line and leaves prepared.stems as it was.
refuses() {
    expected=$1
    shift
    before=$(cksum prepared.stems)
    status=0
    AGENT=1 "$cli" --quiet generate "$@" > refused.out 2> refused.err || status=$?
    test "$status" = 1
    test ! -s refused.out
    printf '%s\n' "$expected" | cmp - refused.err
    test "$(cksum prepared.stems)" = "$before"
}
ln prepared.m4a generate-alias.stems
refuses 'ERR: output file "prepared.stems" already exists (use --force / -f to overwrite)' prepared.m4a
refuses 'ERR: input file "absent.m4a" does not exist' absent.m4a -o prepared.stems -f
refuses 'ERR: building stems container: input and output refer to the same file' prepared.m4a generate-alias.stems -f
printf junk > junk.m4a
refuses 'ERR: building stems container: invalid file format: no mdat box found' junk.m4a -o prepared.stems -f
refuses 'ERR: ONNX model file "absent.onnx" does not exist' prepared.m4a -f --model absent.onnx

# ONNX Runtime is loaded from beside the executable, so this copy finds the stand-in.
mkdir runtime
cp "$cli" runtime/engine-stem-cli
printf 'model' > good.onnx
printf 'bad model' > bad.onnx
unloaded='ERR: initializing ONNX session: initializing ONNX runtime environment:'
with_runtime() {
    cli="$PWD/runtime/engine-stem-cli"
    # macOS reports the path as invoked; Linux reports it with links resolved.
    runtime="$PWD/runtime"
    if test -e /proc/self/exe; then runtime=$(cd runtime && pwd -P); fi
    printf junk > runtime/onnxruntime.so
    refuses "$unloaded failed to load from \`$runtime/onnxruntime.so\`: dlopen failed" \
        prepared.m4a -f --model good.onnx
    printf 'int unrelated;\n' | ${BLOOD_CC:-clang} -shared -fPIC -x c - -o runtime/onnxruntime.so
    refuses "$unloaded $runtime/onnxruntime.so does not export \`OrtGetApiBase\`" \
        prepared.m4a -f --model good.onnx
    ${BLOOD_CC:-clang} -shared -fPIC -fvisibility=hidden "$test_dir/onnxruntime_stub.c" -o runtime/onnxruntime.so
    STUB_VERSION=1.27.9 refuses "$unloaded ort 2.0.0-rc.15 is not compatible with the ONNX Runtime binary found at \`$runtime/onnxruntime.so\`; expected version >= '1.28.x', but got '1.27.9'" \
        prepared.m4a -f --model good.onnx
    refuses 'ERR: initializing ONNX session: creating ONNX session for "bad.onnx": stub rejected the model' \
        prepared.m4a -f --model bad.onnx
    AGENT=1 "$cli" --verbose generate prepared.m4a modelled.stems -m good.onnx > generate.out 2> generate.err
    test ! -s generate.err
    rg -q '^Using ONNX model: good.onnx$' generate.out
    cmp modelled.stems track.stems

    # An interrupt while the model loads stops the run before anything is published.
    printf 'keep me\n' > kept.stems
    STUB_READY="$PWD/ready" AGENT=1 "$cli" --quiet generate prepared.m4a kept.stems -f -m good.onnx 2> interrupted.err &
    pid=$!
    waited=0
    until test -e ready; do
        sleep 0.05
        waited=$((waited + 1))
        test "$waited" -lt 100
    done
    kill -TERM "$pid"
    status=0
    wait "$pid" || status=$?
    test "$status" = 130
    printf '%s\n' 'ERR: building stems container: conversion cancelled' | cmp - interrupted.err
    printf 'keep me\n' | cmp - kept.stems
    test -z "$(find . -name '.*blood-tmp*' -print)"
}
with_runtime
