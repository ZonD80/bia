#!/usr/bin/env python3
"""Make source/flash/MCPs/lang/regions.json: what turns a language into a locale (BCP 47 tag,
es-ES = ISO 639 language + ISO 3166-1 region) everywhere: bia, bia deploy, the cloud.

  names     ISO 3166-1 alpha-2 (and 419) → English country name   (tzdata iso3166.tab)
  zones     IANA timezone → country                                (tzdata zone.tab)
  variants  language → its regions worth choosing between, first = the usual default

tzdata is public domain. Usage: tools/lang-regions.py [zoneinfo dir] [--cloud <platform dir>]"""
import json, pathlib, sys

ZI = pathlib.Path(next((a for a in sys.argv[1:] if not a.startswith("-") and "platform" not in a), "/usr/share/zoneinfo"))
OUT = pathlib.Path(__file__).resolve().parent.parent / "source/flash/MCPs/lang/regions.json"

# Languages whose written or spoken form differs by country (words, spelling, grammar).
VARIANTS = {
    "en": ["US", "GB", "AU", "CA", "IE", "IN", "NZ", "ZA"],
    "es": ["ES", "MX", "AR", "CO", "CL", "PE", "VE", "US", "419"],
    "pt": ["PT", "BR", "AO", "MZ"],
    "fr": ["FR", "CA", "BE", "CH"],
    "de": ["DE", "AT", "CH"],
    "it": ["IT", "CH"],
    "nl": ["NL", "BE"],
    "sv": ["SE", "FI"],
    "zh": ["CN", "TW", "HK", "SG"],
    "ar": ["SA", "EG", "AE", "MA", "JO"],
    "ms": ["MY", "SG"],
    "sw": ["KE", "TZ", "CD"],
}


def tab(name):
    for line in (ZI / name).read_text().splitlines():
        if line and not line.startswith("#"):
            yield line.split("\t")


names = {cc: n for cc, n, *_ in tab("iso3166.tab")}
names.update({"419": "Latin America", "GB": "United Kingdom", "KR": "South Korea", "KP": "North Korea"})
zones = {z: cc for cc, _, z, *_ in tab("zone.tab")}
for lang, regs in VARIANTS.items():
    for r in regs:
        assert r in names, (lang, r)
OUT.write_text(json.dumps({"source": "tzdata (public domain) + tools/lang-regions.py VARIANTS",
                           "names": dict(sorted(names.items())), "zones": dict(sorted(zones.items())),
                           "variants": VARIANTS}, ensure_ascii=False, indent=0) + "\n")
print(OUT, len(names), "regions,", len(zones), "zones")


# --cloud <platform dir>: the cloud's language lists (site picker + API choices), the same
# entries bia deploy offers (bia_deploy::lang::languages): one per country variant.
def cloud(platform):
    cat = json.loads((OUT.parent / "catalog.json").read_text())["languages"]
    base = sorted(((c, v.get("name", c), bool(v.get("voices"))) for c, v in cat.items()),
                  key=lambda x: (x[0] != "en", x[1]))
    rows = []
    for c, n, voice in base:
        for r in VARIANTS.get(c) or [None]:
            rows.append((f"{c}-{r}" if r else c, f"{n} ({names[r]})" if r else n, voice))
    head = "Languages bia greets in, as BCP 47 tags (es-ES): made by agent/tools/lang-regions.py --cloud, the same list bia deploy offers."
    py = [f'"""{head}\nVoice: it can also speak and listen. CODES also takes a plain language (es), for older clients."""', "",
          "LANGUAGES = {"] + [f'    "{t}": {json.dumps(n, ensure_ascii=False)},' for t, n, _ in rows] + ["}", "",
          f"CODES = set(LANGUAGES) | {{{', '.join(json.dumps(c) for c, _, _ in base)}}}", ""]
    (platform / "api/hosting/langs.py").write_text("\n".join(py))
    ts = [f"// {head}", "// voice: it can also speak and listen in it.",
          "export const LANGUAGES: { code: string; name: string; voice: boolean }[] = ["]
    ts += [f"  {{ code: '{t}', name: {json.dumps(n, ensure_ascii=False)}, voice: {str(v).lower()} }}," for t, n, v in rows]
    ts += ["]", "", """/** The browser's locale as one of LANGUAGES (es-ES): the exact tag, else the language without a
 *  region, else its usual country variant; English (US) when bia knows none. */
export function guessLanguage(): string {
  if (typeof navigator === 'undefined') return 'en-US'
  const has = (c: string) => LANGUAGES.some((x) => x.code === c)
  for (const l of (navigator.languages?.length ? navigator.languages : [navigator.language]) as string[]) {
    const [b = '', ...rest] = (l || '').replace(/_/g, '-').split('-')
    const base = b.toLowerCase()
    const region = rest.find((p) => /^([a-z]{2}|\\d{3})$/i.test(p))?.toUpperCase()
    if (region && has(`${base}-${region}`)) return `${base}-${region}`
    if (has(base)) return base
    const first = LANGUAGES.find((x) => x.code.startsWith(base + '-'))
    if (base && first) return first.code
  }
  return 'en-US'
}
"""]
    (platform / "website/app/data/languages.ts").write_text("\n".join(ts))
    print("cloud:", len(rows), "languages")


if "--cloud" in sys.argv:
    cloud(pathlib.Path(sys.argv[sys.argv.index("--cloud") + 1]))
