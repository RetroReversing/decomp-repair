"""Generators for layout_frontiers (tests/module_diff.py): one token stream rendered with different layouts, plus edits."""
from decomprepair import layout_frontiers as LF

STRUCT = sorted(LF.STRUCTURAL)
BODY = ["s32 temp_v0;", "u32 var_a1 = 0;", "temp_v0 = arg0 + 4;", "if (temp_v0 != 0) {", "var_a1 += temp_v0 >> 2;", "}", "func_80001000(var_a1, 0x10);",
        "for (i = 0; i < 8; i++) {", "D_80002000[i] = (u8) temp_v0;", "}", "return var_a1;", "while (x < 3) { x++; }", "// note", "/* block */", "a->b = c;", "x = y << 3;"]
SPECIAL = ["__LINE__", "\\\n", "#line 3", "#define X 1", "#1", "__FILE__", "  # pragma once"]


def toks(rng, n=None):
    import re
    out = []
    for _ in range(n or rng.randint(2, 7)):
        out += LF.TOKEN.findall(rng.choice(BODY))
    return [t for t in out if not t.isspace()]


def render(rng, tokens, style=None):
    style = style or rng.choice(["tight", "spaced", "lines", "mixed", "tabs"])
    out = []
    for i, t in enumerate(tokens):
        out.append(t)
        if t.startswith("//"):
            out.append("\n")
        elif style == "tight":
            out.append(rng.choice(["", " ", " ", ""]))
        elif style == "spaced":
            out.append(" ")
        elif style == "lines":
            out.append("\n" if t in (";", "{", "}") else " ")
        elif style == "tabs":
            out.append("\t" if t in (";", "{") else rng.choice(["\n    ", " ", "  "]))
        else:
            out.append(rng.choice([" ", "\n", "  ", "\n\n  ", ""]))
    s = "".join(out)
    # Tokens that would merge without a space stay separated: add one between two identifier-like neighbours.
    return s


def safe_render(rng, tokens, style=None):
    """Render, keeping the token stream intact (a missing space between words would merge them)."""
    for _ in range(10):
        s = render(rng, tokens, style)
        if [t for t in LF.TOKEN.findall(s) if not t.isspace()] == tokens:
            return s
    return render(rng, tokens, "spaced")


def edited(rng, tokens):
    t = list(tokens)
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        i = rng.randrange(len(t) + 1) if t else 0
        if r < .35 and t:
            t[min(i, len(t) - 1)] = rng.choice(["temp_v1", "0x20", "(s32)", "5", ";"])
        elif r < .65:
            t[i:i] = rng.choice([["(", "u8", ")"], ["x", "+", "1"], [";"], ["}"], ["{"]])
        elif t:
            del t[min(i, len(t) - 1):min(i, len(t) - 1) + rng.randint(1, 3)]
    return t


def header(rng):
    return rng.choice(["", "", "", "", "#define X 1\n", "#line 4\n", "typedef int T;", "__LINE__"])


def maybe_special(rng, s):
    return s + rng.choice(SPECIAL) if rng.random() < .06 else s


def trio(rng):
    base = toks(rng)
    before = safe_render(rng, base)
    layout = safe_render(rng, base) if rng.random() < .85 else safe_render(rng, edited(rng, base))
    after = safe_render(rng, edited(rng, base))
    return maybe_special(rng, before), maybe_special(rng, after), maybe_special(rng, layout)


def safe(rng):
    return [maybe_special(rng, safe_render(rng, toks(rng))), header(rng)]


def equivalent(rng):
    b, a, l = trio(rng)
    return [b, l if rng.random() < .8 else a, header(rng)]


def project(rng):
    base = toks(rng, rng.randint(3, 10))
    other = edited(rng, base) if rng.random() < .6 else base
    if rng.random() < .15:
        other = toks(rng)
    return [maybe_special(rng, safe_render(rng, other)), safe_render(rng, base), header(rng)]


def transplant(rng):
    b, a, l = trio(rng)
    return [b, a, l, header(rng)]


def pool(rng, base):
    return [maybe_special(rng, safe_render(rng, base if rng.random() < .6 else edited(rng, base))) for _ in range(rng.randint(0, 11))]


def offer(rng):
    base = toks(rng)
    return [pool(rng, base), maybe_special(rng, safe_render(rng, base)), header(rng)]


def followups(rng):
    base = toks(rng)
    before = safe_render(rng, base)
    after = safe_render(rng, edited(rng, base))
    return [pool(rng, base) + ([before] if rng.random() < .3 else []), before, after, rng.choice(STRUCT + STRUCT + ["other"]), header(rng)]


def _offer(p, source, hdr):
    state = {"layout_frontiers": list(p)} if p else {}
    LF.offer(state, source, hdr)
    return state.get("layout_frontiers", [])


def _followups(p, before, after, family, hdr):
    return LF.followups({"layout_frontiers": list(p)}, before, after, family, hdr)


FUNCTIONS = {
    "layout_frontiers.safe": safe, "layout_frontiers.equivalent": equivalent, "layout_frontiers.project": project,
    "layout_frontiers.transplant": transplant, "layout_frontiers.offer": offer, "layout_frontiers.followups": followups,
}
WRAPPERS = {"layout_frontiers.offer": _offer, "layout_frontiers.followups": _followups}
