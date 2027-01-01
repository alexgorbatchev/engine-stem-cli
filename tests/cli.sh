#!/bin/sh
set -eu

case "$1" in
    /*) cli=$1 ;;
    *) cli=$PWD/$1 ;;
esac
test_dir=$(cd "$(dirname "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$scratch"

# Synthetic silence tests the container and decoder without depending on a recording.
ffmpeg -nostdin -v error -f lavfi -i anullsrc=channel_layout=7.1:sample_rate=44100 \
    -t 0.25 -c:a aac 'clear track.m4a'
ffmpeg -nostdin -v error -f lavfi -i anullsrc=channel_layout=stereo:sample_rate=44100 \
    -t 0.25 -c:a aac 'stereo.m4a'

"$cli" --help | rg -q 'inspect|Inspect'
# Help, usage errors, completion and skill instructions follow the released CLI.
AGENT=1 "$cli" --help | rg -q '^ALERT: Agents must read `AGENT=1 engine-stem-cli skill` before using this tool\.$'
COLUMNS=40 AGENT=0 "$cli" extract --help | rg -q '^  -o, --output-dir <path>$'
status=0
AGENT=1 "$cli" info > usage.out 2> usage.err || status=$?
test "$status" = 1
test ! -s usage.out
rg -q '^error: the following required arguments were not provided:$' usage.err
rg -q '^Usage: engine-stem-cli info <file>$' usage.err
for shell in bash zsh fish elvish powershell; do
    "$cli" completion "$shell" > "completion.$shell"
    rg -q 'engine-stem-cli' "completion.$shell"
    rg -q 'generate' "completion.$shell"
done
bash -n completion.bash
zsh -n completion.zsh
test "$("$cli" --version)" = v1.2.0
"$cli" skill | rg -q '^  npx skills add alexgorbatchev/engine-stem-cli --skill engine-stem-cli$'
mkdir -p installed/engine-stem-cli
status=0
AGENT=1 "$cli" skill install installed 2> install.err || status=$?
test "$status" = 1
rg -q '^ERR: skill destination already exists: installed/engine-stem-cli$' install.err
printf '%s\n' x > not-a-directory
AGENT=1 "$cli" skill install not-a-directory 2> install.err && exit 1
rg -q '^ERR: Not a directory \(os error 20\)$' install.err
# A terminal gets the metadata table.
AGENT=0 "$cli" info 'clear track.m4a' | rg -q '^│ Chunk Count  │ 1 '
AGENT=1 "$cli" info absent.m4a 2> absent.err && exit 1
rg -q '^ERR: reading file "absent.m4a": No such file or directory \(os error 2\)$' absent.err
AGENT=1 "$cli" extract 'clear track.m4a' not-a-directory/sub 2> nested.err && exit 1
rg -q '^ERR: creating output directory "not-a-directory/sub": Not a directory \(os error 20\)$' nested.err
AGENT=1 "$cli" info 'clear track.m4a' | rg -q '^chunk_count:1$'
"$cli" info --json 'clear track.m4a' | jq -e '
    keys == (["FileSize", "MdatOffset", "MdatSize", "MoovOffset", "MoovSize", "SampleCount",
        "ChunkCount", "IsEncrypted", "ChannelCount", "SampleRate"] | sort)
    and .SampleCount > 0 and .IsEncrypted == false and .ChannelCount == 8 and .SampleRate == 44100
' >/dev/null

AGENT=1 "$cli" extract 'clear track.m4a' 'dry run' --dry-run | rg -q "^dry_run: .*'[^']*/dry run/vocals.wav'"
test ! -e 'dry run'
test -z "$(AGENT=1 "$cli" --quiet extract 'clear track.m4a' 'wav output')"
AGENT=0 "$cli" extract 'clear track.m4a' --output-dir='m4a output' --format=M4A > extract.out
rg -q '^\[OK\] Successfully extracted stems:$' extract.out

for stem in vocals drums bass other; do
    for format in wav m4a; do
        file="$format output/$stem.$format"
        test "$(ffprobe -v error -select_streams a:0 -show_entries stream=channels -of csv=p=0 "$file")" = 2
    done
done

checksum_wav=$(cksum 'wav output/vocals.wav')
if AGENT=1 "$cli" extract stereo.m4a 'wav output' > stereo.out 2> stereo.err; then
    printf '%s\n' 'Extraction accepted a file with only two channels' >&2
    exit 1
fi
rg -q '^ERR: FFmpeg could not decode clear stem audio:' stereo.err
test "$(cksum 'wav output/vocals.wav')" = "$checksum_wav"
test -z "$(find . -name '.*engine-stem-cli-*' -print)"

mkdir collision
ln 'clear track.m4a' collision/vocals.m4a
checksum=$(cksum 'clear track.m4a')
if AGENT=1 "$cli" extract 'clear track.m4a' collision --format=m4a > collision.out 2> collision.err; then
    printf '%s\n' 'Extraction accepted an output that was a hard link to the input' >&2
    exit 1
fi
rg -q '^ERR: input and output refer to the same file:' collision.err
test "$(cksum 'clear track.m4a')" = "$checksum"
test ! -e collision/drums.m4a

printf '%s\n' 'keep me' > 'wav output/notes.txt'
printf '%s\n' 'replace me' > 'wav output/vocals.wav'
AGENT=1 "$cli" --quiet extract 'clear track.m4a' 'wav output'
test "$(cksum 'wav output/vocals.wav')" = "$checksum_wav"
test "$(cat 'wav output/notes.txt')" = 'keep me'

# The key binaries and the encrypted container are synthetic; no installation is read.
python3 -B "$test_dir/stem_fixture.py" 'clear track.m4a' .
mkdir temporary
export TMPDIR="$scratch/temporary" ENGINE_DJ_APP_PATH="$scratch/engine"
"$cli" info --json track.stems | jq -e '.IsEncrypted == true' >/dev/null
AGENT=1 "$cli" info track.stems | rg -q '^encryption:Encrypted \(Engine DJ Stems\)$'

AGENT=1 "$cli" decrypt track.stems --verbose > decrypt.out
cmp track.m4a 'clear track.m4a'
rg -q '^INFO: Decrypting track.stems -> track.m4a\.\.\.$' decrypt.out
rg -q '^Sample table: [0-9]+ samples across 1 chunk$' decrypt.out
rg -q '^OK: Successfully decrypted to track.m4a$' decrypt.out
"$cli" info --json track.m4a | jq -e '.IsEncrypted == false' >/dev/null

# Fails with one line that matches the pattern and leaves the named file as it was.
refuses() {
    expected=$1 kept=$2
    shift 2
    before=$(cksum "$kept")
    status=0
    AGENT=1 "$cli" --quiet decrypt "$@" > refused.out 2> refused.err || status=$?
    test "$status" = 1
    test ! -s refused.out
    test "$(wc -l < refused.err)" -eq 1
    rg -q "$expected" refused.err
    test "$(cksum "$kept")" = "$before"
}
printf '%s\n' 'keep me' > existing.m4a
ln track.stems alias.m4a
refuses '^ERR: output file "existing.m4a" already exists' existing.m4a track.stems existing.m4a
refuses '^ERR: input and output refer to the same file$' track.stems track.stems alias.m4a --force
refuses '^ERR: input file "absent.stems" does not exist$' existing.m4a absent.stems existing.m4a -f
refuses '^ERR: decrypting sample 0: ' existing.m4a 'clear track.m4a' existing.m4a -f
(
    export ENGINE_DJ_APP_PATH="$scratch/wrong engine"
    refuses '^ERR: decrypting sample [0-9]+: ' existing.m4a track.stems existing.m4a -f
)
head -c "$(($(wc -c < track.stems) / 2))" track.stems > cut.stems
refuses '^ERR: box extends beyond its parent$' existing.m4a cut.stems existing.m4a -f
mkdir locked
chmod 555 locked
refuses '^ERR: creating output file: Permission denied' existing.m4a track.stems locked/new.m4a
chmod 755 locked
test -z "$(find . -name '.*blood-tmp*' -print)"
AGENT=1 "$cli" --quiet decrypt track.stems existing.m4a -f
cmp existing.m4a 'clear track.m4a'

AGENT=1 "$cli" extract track.stems 'encrypted output' > extract.out
rg -q '^INFO: Decrypting track.stems for stem extraction\.\.\.$' extract.out
for stem in vocals drums bass other; do
    cmp "encrypted output/$stem.wav" "wav output/$stem.wav"
done
AGENT=1 "$cli" extract track.stems 'dry run' --dry-run | rg -q "^dry_run: .*engine-stem-cli-decrypted"
test ! -e 'dry run'
if ENGINE_DJ_APP_PATH="$scratch/wrong engine" AGENT=1 "$cli" --quiet extract track.stems 'dry run' 2> wrong.err; then
    printf '%s\n' 'Extraction accepted a key that does not fit' >&2
    exit 1
fi
rg -q '^ERR: decrypting input: decrypting sample ' wrong.err
test ! -e 'dry run'
test -z "$(ls -A temporary)"

# Encryption with the same synthetic key writes the container the fixture encrypted with OpenSSL.
mkdir encrypting
cp 'clear track.m4a' 'encrypting/song.m4a'
AGENT=1 "$cli" encrypt encrypting/song.m4a --verbose > encrypt.out
cmp encrypting/song.stems track.stems
rg -q '^INFO: Encrypting encrypting/song.m4a -> encrypting/song.stems\.\.\.$' encrypt.out
rg -q '^Added [0-9]+ bytes of PKCS#7 padding$' encrypt.out
rg -q '^Wrote encrypted output: encrypting/song.stems \([0-9]+ bytes\)$' encrypt.out
rg -q '^OK: Successfully encrypted to encrypting/song.stems$' encrypt.out
"$cli" info --json encrypting/song.stems | jq -e '.IsEncrypted == true' >/dev/null
"$cli" --quiet decrypt encrypting/song.stems encrypting/back.m4a
cmp encrypting/back.m4a 'clear track.m4a'
AGENT=0 "$cli" encrypt 'clear track.m4a' encrypting/human.stems > human.out
rg -q '^\[OK\] Successfully encrypted to encrypting/human.stems$' human.out

# Fails with one line that matches the pattern and leaves the named file as it was.
refuses_encryption() {
    expected=$1 kept=$2
    shift 2
    before=$(cksum "$kept")
    status=0
    AGENT=1 "$cli" --quiet encrypt "$@" > refused.out 2> refused.err || status=$?
    test "$status" = 1
    test ! -s refused.out
    test "$(wc -l < refused.err)" -eq 1
    rg -q "$expected" refused.err
    test "$(cksum "$kept")" = "$before"
}
ln 'clear track.m4a' clear-alias.stems
refuses_encryption '^ERR: output file "existing.m4a" already exists' existing.m4a 'clear track.m4a' existing.m4a
refuses_encryption '^ERR: input and output refer to the same file$' 'clear track.m4a' 'clear track.m4a' clear-alias.stems --force
refuses_encryption '^ERR: input file "absent.m4a" does not exist$' existing.m4a absent.m4a existing.m4a -f
refuses_encryption '^ERR: invalid file format: no mdat box found$' existing.m4a refused.out existing.m4a -f
(
    export ENGINE_DJ_APP_PATH="$scratch/absent engine"
    if test ! -e '/Applications/Engine DJ.app'; then
        refuses_encryption '^ERR: initializing cipher: ' existing.m4a 'clear track.m4a' existing.m4a -f
    fi
)
test -z "$(find . -name '.*blood-tmp*' -print)"

sh "$test_dir/generate.sh" "$cli" "$test_dir"

python3 -B "$test_dir/failure_paths.py" "$cli" "$scratch/clear track.m4a" "$scratch/track.stems" "$scratch"
