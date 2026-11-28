#!/usr/bin/env bash
# Fetch an immutable CI input before making it available to the next step.
set -euo pipefail

if [[ $# != 3 ]]; then
    echo "Usage: $0 URL SHA256 DESTINATION" >&2
    exit 2
fi
url=$1
digest=$2
destination=$3
if [[ ! $digest =~ ^[[:xdigit:]]{64}$ ]]; then
    echo 'Expected a SHA-256 digest' >&2
    exit 2
fi
temporary=$(mktemp "$(dirname -- "$destination")/.download.XXXXXXXX")
trap 'rm -f -- "$temporary"' EXIT
curl --fail --location --silent --show-error \
    --retry 3 --retry-all-errors --retry-max-time 1000 \
    --connect-timeout 20 --max-time 900 \
    --output "$temporary" "$url"
printf '%s  %s\n' "$digest" "$temporary" | sha256sum --check
mv -fT -- "$temporary" "$destination"
