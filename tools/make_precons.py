"""Builds assets/precons.json, the website's precon list, from the full
decklists in ..\\..\\precons\\precons.json (made by fetch_precons.py there).

The website gets each deck as the importer's own text ("Commander" and
"Deck" sections, "1 Sol Ring (C13) 259 *F*"), so opening a precon is the
same as pasting its list: every card resolves to the printing in the box.
Sideboards, planes and schemes are left out (not part of the 100).

    python tools/make_precons.py
"""
import io
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = os.path.join(HERE, "..", "..", "precons", "precons.json")
OUT = os.path.join(HERE, "..", "assets", "precons.json")

FINISH = {"foil": " *F*", "etched": " *E*"}


def line(card):
    return "{} {} ({}) {}{}".format(
        card["count"], card["name"], card["set"].upper(), card["number"], FINISH.get(card["finish"], "")
    )


def main():
    with io.open(SRC, encoding="utf-8") as f:
        src = json.load(f)
    decks = []
    for d in src["decks"]:
        cmd = [line(c) for c in d["cards"] if c["board"] == "commander"]
        main_ = [line(c) for c in d["cards"] if c["board"] == "main"]
        text = "Commander\n" + "\n".join(cmd) + "\n\nDeck\n" + "\n".join(main_)
        decks.append({
            "name": d["name"],
            "set": d["set"],
            "date": d["release_date"],
            "commanders": d["commanders"],
            "colours": "".join(
                sorted({ch for c in d["cards"] if c["board"] == "commander" for ch in c.get("color_identity") or ""},
                       key="WUBRG".index)
            ),
            "list": text,
        })
    decks.sort(key=lambda d: (d["date"], d["name"]), reverse=True)
    out = {"fetched": src["fetched"], "decks": decks}
    with io.open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, ensure_ascii=False, separators=(",", ":"))
    print("{} decks, {:,} bytes -> {}".format(len(decks), os.path.getsize(OUT), os.path.normpath(OUT)))


if __name__ == "__main__":
    main()
