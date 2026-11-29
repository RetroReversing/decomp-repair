"""Generators for goto_ladder_switch (tests/module_diff.py): m2c's goto ladders (the module's own test source with its
constants moved, and random ladders of equality tests, range splits and shared tail blocks) plus mutations that make the
parser or the analysis decline (returns, other exits, a second tested variable, ranges, leading-zero numbers)."""
from modgen.common import mutate

SOURCE = '''s32 f(s32 *o, s32 id) {
    s32 other = 1;

    if (o[0] & 1) {
        s32 last;
        other = 0;
        if (id == 0x153) goto to2FC;
        if (id < 0x154) {
            if (id == 7) goto to2FB;
            if (id < 8) {
                if (id == 2) id = 0x2FA;
                else other = 1;
                goto joined;
            }
            last = 0x10B;
            goto check;
        }
        if (id == 0x2A9) goto to302;
        last = 0x46D;
    check:
        if (id == last) {
            id = 0x2FC;
            goto joined;
        }
        other = 1;
        goto joined;
    to2FC: id = 0x2FC; goto joined;
    to2FB: id = 0x2FB; goto joined;
    to302: id = 0x302;
    }
joined:
    if (other) {
        id += 1;
    }
    return id;
}
'''
EDITS = [("goto to2FC;", "return 1;"), ("goto joined;\n        }", "goto elsewhere;\n        }"), ("if (id < 8)", "if (o[1] < 8)"),
         ("if (id == 0x153) goto to2FC;", "if (id >= 0x153) goto to2FC;"), ("0x153", "0x1530"), ("0x10B", "010"), ("last = 0x10B;", "last = 0x10B; last = 7;"),
         ("s32 last;", "s32 last; s32 q;"), ("other = 0;", "other = 0; q = 1;"), ("id = 0x2FC;", "id = last;"), ("joined:", "elsewhere:"),
         ("if (o[0] & 1) {", "if (o[0] & 1) {\n        id = 4;"), ("    to302: id = 0x302;\n", "    to302: id = 0x302; goto joined;\n"), ("else other = 1;", "else { other = 1; }"),
         ("0x2A9", "0x2AB"), ("== 7", "== 8"), ("0x46D", "0x46E"), ("id == 2", "id == 3"), ("(id == last)", "(id != last)"), ("goto check;", "goto missing;"),
         ("s32 other = 1;", "s32 other = 1;\n    u32 spare;"), ("to2FB:", "to2FC:"), ("0x154", "0x2000")]


def ladder(rng):
    values = sorted(rng.sample(range(0, rng.choice([20, 300, 3000])), rng.randint(3, 8)))
    labels = {v: f"to{v:X}" for v in values}
    lines = ["s32 f(s32 *o, s32 id) {", "    s32 other = 1;", "", "    if (o[0] & 1) {", "        other = 0;"]
    results = {}
    for v in values:
        results[v] = rng.choice([v + 100, 0x2FC, 0x300, v * 2])
    shared = rng.random() < .5
    for v in values:
        form = rng.random()
        if form < .55:
            lines.append(f"        if (id == {hex(v)}) goto {labels[v]};")
        elif form < .8:
            lines.append(f"        if (id == {v}) {{ id = {hex(results[v])}; goto joined; }}")
        else:
            lines.append(f"        if (id < {v + 1}) {{\n            if (id == {v}) goto {labels[v]};\n            other = 1;\n            goto joined;\n        }}")
    lines.append("        other = 1;")
    lines.append("        goto joined;")
    for v in values:
        lines.append(f"    {labels[v]}: id = {hex(results[v])}; goto joined;")
    lines += ["    }", "joined:", "    if (other) {", "        id += 1;", "    }", "    return id;", "}", ""]
    return "\n".join(lines)


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2)) if rng.random() < .45 else mutate(rng, ladder(rng), EDITS[:4] + EDITS[11:14], rounds=(0, 0, 0, 1))
    if rng.random() < .2:
        src = src.replace("0x", "0X", 2)
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"goto_ladder_switch.variants": args}
