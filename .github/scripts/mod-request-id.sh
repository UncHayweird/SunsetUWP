#!/usr/bin/env bash
# The mod id of a native mod request (docs/xbox/MOD-INSTALL.md): reads the issue's body on stdin
# and prints the id under the form's "### Mod id" heading, or nothing when it isn't one. The
# same rule as the registry's ids (horizon-mod-package index.rs `valid_id`): [a-z0-9_], 1 to 64
# long. Used by mod-request.yml and xbox-horizon.yml's `notify`.
set -euo pipefail
lines=$(tr -d '\r' | awk '
  /^### / { here = ($0 ~ /^### Mod id[[:space:]]*$/); next }
  here { gsub(/^[[:space:]]+|[[:space:]]+$/, ""); if ($0 != "") print }')
id=$(printf '%s' "$lines" | tr 'A-Z' 'a-z')
if [[ "$id" =~ ^[a-z0-9_]{1,64}$ ]]; then
  printf '%s\n' "$id"
fi
