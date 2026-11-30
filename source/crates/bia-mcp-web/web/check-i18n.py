#!/usr/bin/env python3
"""Every tr('KEY') in the web app has an English text, and Spanish and Catalan have every key with the same
{placeholders}. Run: python3 web/check-i18n.py (exits 1 on a problem)."""
import json, re, sys, pathlib

here = pathlib.Path(__file__).parent
def load(lang):
    s = (here / f"i18n-{lang}.js").read_text()
    return json.loads(s[s.index(f"BIA_I18N.{lang} = ") + len(f"BIA_I18N.{lang} = "):s.rindex(";")])
en, bad = load("en"), []
used = set()
for f in ("app.js", "keys.js", "hitl.html", "display.html"):
    used |= set(re.findall(r"\b(?:tr|keyMsg)\('([A-Z0-9_]+)'", (here / f).read_text()))
used.add("LANGUAGE")  # i18n.js: the language menu's label
bad += [f"used but not in English: {k}" for k in sorted(used - set(en))]
bad += [f"English text never used: {k}" for k in sorted(set(en) - used)]
for lang in ("es", "ca"):
    d = load(lang)
    bad += [f"{lang} misses {k}" for k in sorted(set(en) - set(d))]
    bad += [f"{lang} has unknown {k}" for k in sorted(set(d) - set(en))]
    bad += [f"{lang} {k}: placeholders differ" for k in en if k in d
            and set(re.findall(r"\{\w+\}", en[k])) != set(re.findall(r"\{\w+\}", d[k]))]
print("\n".join(bad) or f"translations complete: {len(en)} texts in en, es, ca")
sys.exit(1 if bad else 0)
