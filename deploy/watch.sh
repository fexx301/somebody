#!/bin/bash
# Keeps a copy of a ballot's paper and its cards somewhere else than on its server, and fails when the site or its node
# has stopped. With the copy anyone can send the cards home, even if the server is lost:
#   somebody home FOLDER --node URL
# Usage: deploy/watch.sh SITE FOLDER
set -euo pipefail
site=${1:?"which site?"} folder=${2:?"which folder?"}
site=${site%/}
mkdir -p "$folder"
for what in ballot cards; do
  curl -fsS -m 30 --retry 3 --retry-delay 5 --retry-all-errors "$site/api/$what" -o "$folder/$what.new"
  python3 -m json.tool "$folder/$what.new" >/dev/null # all of it, not half
  mv "$folder/$what.new" "$folder/$what.json"
done
python3 - "$folder" <<'PY'
import json, sys, time
ballot, cards = (json.load(open(f"{sys.argv[1]}/{what}.json")) for what in ("ballot", "cards"))
age = int(time.time()) - ballot["time"]
print(f"{len(cards)} cards kept. Newest block {ballot['tip']}, {age} seconds old.")
if age > 1200:
    sys.exit("The node has stopped following the chain.")
PY
