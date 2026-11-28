"""Generators for gbi_block_cursor (tests/module_diff.py): display-list runs `gfx->w0 = A; gfx->w1 = B; gfx++;` and `dl = gfx++;` copies."""
from . import common

NAMES = ["func_80001234", "foo", "Foo::bar"]
PTRS = ["gfx", "dl", "g", "p"]


def run(rng, ind, p):
    step = rng.choice([f"{p}++;", f"{p} += 1;", f"{p}+=1;", f"{p} += 2;", f"{p}--;"])
    first = f"{ind}{p}->w0 = {rng.choice(['0xDE000000', 'x', p + '->w1'])};"
    return [first, f"{ind}{p}->w1 = {rng.choice(['y', '0', '(u32)&D_80001000', p])};", ind + step]


def copy(rng, ind, d, c):
    out = [f"{ind}{d} = {c}++;"]
    for _ in range(rng.randint(0, 4)):
        k = rng.random()
        if k < .5:
            out.append(f"{ind}{d}->{rng.choice(['w0', 'w1', 'words'])} = {rng.choice(['A', 'B', d, c, '0'])};")
        elif k < .6:
            out.append("")
        elif k < .7:
            out.append(rng.choice([f"{ind}break;", f"{ind}{d} = {c};", f"{ind}  x = 1;", f"{ind}}}", f"{ind}x = {c};", f"{ind}if (a) {{"]))
        else:
            out.append(ind + rng.choice(["x = 1;", "foo(a, b);", f"{c}->w0 = 1;", f"y = {d}->w1;"]))
    return out


def source(rng, name):
    params = ", ".join(rng.sample([f"Gfx *{p}" for p in PTRS] + ["s32 a", "const Gfx *g"], rng.randint(2, 4)))
    decls = [f"    {rng.choice(['Gfx', 'Mtx', 'Vtx'])} *{p};" for p in rng.sample(PTRS, rng.randint(1, 3))]
    lines = []
    for _ in range(rng.randint(0, 4)):
        ind = rng.choice(["    ", "    ", "        ", "\t"])
        k = rng.random()
        if k < .4:
            lines += run(rng, ind, rng.choice(PTRS))
        elif k < .75:
            d, c = rng.sample(PTRS, 2)
            lines += copy(rng, ind, d, c)
        elif k < .85:
            lines.append(ind + rng.choice(["// gfx->w0 = 1;", "/* dl = gfx++; */", "x = dl;", "dl = 0;", "dl = gfx;"]))
        else:
            lines.append(ind + common.c_text(rng, 4))
    tail = rng.choice(["", "    dl = 0;", "    x = dl;", "    return dl;", "    dl->w0 = 1;"])
    brace = rng.choice([" {", "\n{"])
    return f"void {name}({params}){brace}\n" + "\n".join(decls + lines + [tail]) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name if rng.random() < .95 else "other"]


def rewrite_args(rng):
    return args(rng) + [rng.choice([["run", "copy"], ["run"], ["copy"], [], ["other"]])]


FUNCTIONS = {"gbi_block_cursor.variants": args, "gbi_block_cursor.rewrite": rewrite_args}
