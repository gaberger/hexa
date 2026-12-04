#!/usr/bin/env bash
# Run one test of a Claude Code mod alone: the `.tsx` runner in
# .hexa/project.json test.runners, so `hexa spec verify` can hold a scenario
# to a single test of a mod (ADR-2612030826 §3).
#
#   scripts/test-mod-one.sh <mod>/tests/<file>.test.tsx '<test name>'
#
# `claude plugin test` runs every test of a mod and has no filter. This copies
# the mod to a scratch folder, keeps only the named file, and wraps its `test`
# so every test but the named one is left out. A name that matches no test
# runs nothing, and the counted output says 0 pass: a vacuous run, which hexa
# fails. Development tooling only: nothing at runtime calls it.
set -euo pipefail

file=${1:?usage: test-mod-one.sh <test file> <test name>}
name=${2:?usage: test-mod-one.sh <test file> <test name>}

# The mod is the folder holding .claude-plugin/ at or above the test file.
mod=$(cd "$(dirname "$file")" && pwd)
while [ ! -d "$mod/.claude-plugin" ]; do
  [ "$mod" = / ] && { echo "test-mod-one: no .claude-plugin/ above $file" >&2; exit 2; }
  mod=$(dirname "$mod")
done
rel=${file#"$mod"/}
[ "$rel" = "$file" ] && rel=$(realpath --relative-to="$mod" "$file")

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp -r "$mod/." "$scratch/"
# Only the named file's tests run: every other test file is removed.
find "$scratch" -name '*.test.ts' -o -name '*.test.tsx' | while read -r t; do
  [ "$t" = "$scratch/$rel" ] || rm -f "$t"
done

# Rename the kit's `test` and define one that registers the named test alone.
target="$scratch/$rel"
grep -q "import { expect, test } from 'claude-code/testing'" "$target" || {
  echo "test-mod-one: $rel does not import { expect, test } from 'claude-code/testing'" >&2
  exit 2
}
# The name as a JS string literal, then escaped for sed's replacement text:
# non-ASCII stays literal (sed reads the \u of a JSON escape as "uppercase the
# next character", so ▶ became 25b6 and the test was never found), and the
# backslash, & and the | delimiter are escaped.
wanted=$(printf '%s' "$name" | python3 -c 'import json,sys; s=json.dumps(sys.stdin.read(), ensure_ascii=False); print(s.replace("\\", "\\\\").replace("&", "\\&").replace("|", "\\|"))')
sed -i "s|import { expect, test } from 'claude-code/testing'|import { expect, test as kitTest } from 'claude-code/testing'\nconst test = ((n: string, ...rest: any[]) => (n === $wanted ? (kitTest as any)(n, ...rest) : undefined)) as typeof kitTest|" "$target"

exec claude plugin test "$scratch"
