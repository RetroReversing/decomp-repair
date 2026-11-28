"""Generators for field_mask_defer (tests/module_diff.py): runs of adjacent field extractions `x = (v >> k) & M;` in blocks."""
from . import common


def stmt(rng, names):
    lhs = rng.choice(names)
    v = rng.choice(["v", "w", "arg0", "a"])
    k = rng.choice(["5", "10", "0x5", "3u", "15"])
    m = rng.choice(["0x1F", "0x1f", "31", "7", "0xFFu"])
    return rng.choice([
        f"{lhs} = ({v} >> {k}) & {m};"] * 6 + [
        f"{lhs} = ({v} >> {k}) & {m};  ",
        f"{lhs} = {v} >> {k};", f"{lhs} &= {m};", f"{lhs} = {rng.choice(names)} & {m};", f"{lhs} = {v};", f"{lhs} += {v};", f"{lhs} = g({v});",
        f"{lhs}++;", f"{lhs} = {v} + 1;", f"{lhs} = (({v} + 1) >> {k}) & {m};", f"{lhs} = ({v} >> {k}) & {m} & 1;", f"{lhs} = (s32) ({v} >> {k}) & {m};",
        f"{lhs} |= ({v} >> {k});", f"{lhs} &= ({v} >> {k}) & {m};"])


def block(rng, ind):
    names = ["a", "b", "c", "x"]
    lines = [stmt(rng, names) for _ in range(rng.randint(2, 5))]
    if rng.random() < .25:
        lines.insert(rng.randrange(len(lines)), rng.choice(["if (a) { b = 1; }", "g();", "label:", "{ a = (v >> 2) & 3; b = (v >> 4) & 3; }"]))
    sep = rng.choice(["\n", "\n", " ", "\n\n"])
    return sep.join(ind + l for l in lines) + "\n"


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    decls = "    s32 a, b;\n    s32 c;\n    s32 x;\n" if rng.random() < .8 else "    u32 a;\n    u32 b;\n    u32 c;\n    u32 x;\n"
    body = block(rng, "    ")
    if rng.random() < .4:
        body += "    if (v) {\n" + block(rng, "        ") + "    }\n"
    if rng.random() < .1:
        body += "    asm(\"nop\");\n"
    return [f"void {name}(s32 v, s32 w) {{\n{decls}{body}}}\n", name if rng.random() < .95 else "other"]


FUNCTIONS = {"field_mask_defer.variants": args}
