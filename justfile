# engine-stem-cli (Blood)

default:
    @just --list

# Prepare development dependencies
setup:
    blood --version
    blood pkg fetch

# Run the CLI in human mode
run *args:
    blood run -- {{ args }}

# Build the distributable binary into ./bin
build:
    mkdir -p bin
    blood build --release -o bin/engine-stem-cli

unit *filter:
    blood test --engine native --guard {{ filter }}

integration:
    #!/bin/sh
    set -eu
    mkdir -p .tmp
    scratch=$(mktemp -d .tmp/engine-stem.XXXXXX)
    trap 'rm -rf "$scratch"' EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    blood build -o "$scratch/engine-stem-cli"
    sh tests/cli.sh "$scratch/engine-stem-cli"

test: unit integration

lint:
    blood lint

check:
    blood check
    blood lint
    just test

# Remove ignored, reinstallable outputs and expired scratch files
clean:
    #!/bin/sh
    set -eu
    git config --no-includes --file .cleanup --list >/dev/null
    targets=$(git config --no-includes --file .cleanup --get-all clean.path) || test "$?" -eq 1
    printf '%s\n' "$targets" | while IFS= read -r target; do
        case "$target" in
            '') continue ;;
            /*|../*|*/../*|*/..|..|.|./*|*/./*) exit 1 ;;
            */) [ -d "$target" ] && [ ! -L "${target%/}" ] || continue ;;
            *) [ -f "$target" ] && [ ! -L "$target" ] || continue ;;
        esac
        git --literal-pathspecs clean -fdX -- "$target"
    done
    if [ -d .tmp ] && [ ! -L .tmp ] && git check-ignore -q -- .tmp/; then
        find .tmp -xdev -mindepth 1 -maxdepth 1 -type f -mtime +0 -ctime +0 \
            -exec git --literal-pathspecs clean -fX -- {} +
    fi
