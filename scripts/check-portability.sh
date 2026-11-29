#!/usr/bin/env bash
# Fails on shell constructs that work on GNU/Linux but break on macOS.
# The shared gate runs `bash scripts/check-portability.sh --strict` on
# ubuntu and macOS; without --strict findings are warnings (exit 0), which
# is how the pre-commit hook uses it.
# Run through the gate or directly.
set -euo pipefail

strict=0
if [ "${1:-}" = "--strict" ]; then
  strict=1
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
self=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")
failures=0

report() {
  if [ "$strict" -eq 1 ]; then
    echo "portability: $1" >&2
    failures=$((failures + 1))
  else
    echo "portability (warning): $1" >&2
  fi
}

while IFS= read -r file; do
  # Skip this script: it necessarily names the patterns it looks for.
  if [ "$file" = "$self" ]; then
    continue
  fi
  # GNU readlink -f has no macOS equivalent.
  if grep -n -E '(^|[^a-z-])readlink -f([^a-z]|$)' "$file" >/dev/null; then
    report "$file uses readlink -f (missing on macOS)"
  fi
  # GNU date -d; macOS uses date -j -f.
  if grep -n -E '(^|[^a-z-])date +-d([^a-z]|$)' "$file" >/dev/null; then
    report "$file uses date -d (missing on macOS)"
  fi
  # sed -i without a backup suffix fails on BSD sed.
  if grep -n -E '(^|[^a-z-])sed +-i([^ '"'"']|$)' "$file" >/dev/null; then
    report "$file uses sed -i without a backup suffix (fails on BSD sed)"
  fi
  # grep -P (PCRE) is unavailable in BSD grep; use awk or grep -E.
  if grep -n -E '(^|[^a-z-])grep +-P([^a-z]|$)' "$file" >/dev/null; then
    report "$file uses grep -P (unavailable on macOS)"
  fi
  # stat -c is GNU-only; macOS uses stat -f.
  if grep -n -E '(^|[^a-z-])stat +-c([^a-z]|$)' "$file" >/dev/null; then
    report "$file uses stat -c (missing on macOS)"
  fi
  # realpath is not installed by default on macOS.
  if grep -n -E '(^|[^a-z-])realpath([^a-z]|$)' "$file" >/dev/null; then
    report "$file uses realpath (not installed by default on macOS)"
  fi
  # which is unportable; command -v works everywhere.
  if grep -n -E '(^|[^a-z-])which +[a-z]' "$file" >/dev/null; then
    report "$file uses which (use command -v instead)"
  fi
  # shopt -s globstar and ** globs need bash 4+; stock macOS bash is 3.2.
  if grep -n -E '(^|[^a-z-])shopt +-s +globstar' "$file" >/dev/null; then
    report "$file enables globstar (needs bash 4+, stock macOS bash is 3.2; use find instead)"
  fi
  if grep -n -F '**/' "$file" >/dev/null; then
    report "$file uses a **/ glob (needs globstar, i.e. bash 4+; use find instead)"
  fi
  # Hardcoded interpreters break on systems without /bin/bash (e.g. NixOS).
  first=$(head -n 1 "$file")
  if [ "$first" != "#!/usr/bin/env bash" ]; then
    report "$file has shebang '$first' (expected '#!/usr/bin/env bash')"
  fi
done < <(find "$root/scripts" "$root/deploy" -type f -name '*.sh' 2>/dev/null)

if [ "$failures" -gt 0 ]; then
  echo "portability: $failures finding(s), failing under --strict" >&2
  exit 1
fi
echo "portability: ok"
