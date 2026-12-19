"""Builds assets/set_sizes.json: each set's main-set size (the "281" in
"123/281"), for What's My Set Missing?'s "Main set only".

Scryfall gives a set's printed size for older sets only (none for Murders
at Karlov Manor, Bloomburrow, Foundations...), so the app falls back to
MTGJSON's baseSetSize, kept here by set code. The app compiles the file in
(about 10 KB), so it works on the website and the desktop alike.

    python tools/make_set_sizes.py

Run it again when new sets come out.
"""
import datetime
import io
import json
import os
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "set_sizes.json")
URL = "https://mtgjson.com/api/v5/SetList.json"


def main():
    req = urllib.request.Request(URL, headers={"User-Agent": "edh-builder-tools/1.0", "Accept": "application/json"})
    with urllib.request.urlopen(req) as resp:
        data = json.load(resp)["data"]
    sizes = {
        s["code"].lower(): s["baseSetSize"]
        for s in data
        if not s.get("isOnlineOnly") and s.get("baseSetSize", 0) > 0
    }
    out = {"fetched": datetime.date.today().isoformat(), "sizes": dict(sorted(sizes.items()))}
    with io.open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, separators=(",", ":"))
    print("{} sets, {:,} bytes -> {}".format(len(sizes), os.path.getsize(OUT), os.path.normpath(OUT)))


if __name__ == "__main__":
    main()
