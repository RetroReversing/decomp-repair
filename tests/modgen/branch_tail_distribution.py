"""Generators for branch_tail_distribution.variants (a small unsigned arithmetic/store tail after a complete braced if / else-if / else chain, copied
into each arm) and measured_state_store_arms (two arms each selecting a halfword constant, one raw word store, then `*((s16 *)...) = next;`)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

TYPEDEFS = "typedef int s32; typedef unsigned int u32; typedef short s16; typedef unsigned char u8; typedef unsigned short u16; typedef signed char s8;\n"
ARCHES = ["mips", "mips", "x86", "ppc", "arm", None]


def variants_args(rng):
    members = [rng.choice(["u32"] * 8 + ["s32", "u16", "unsigned int"]) for _ in range(2)]
    rec = f"typedef struct {{ {members[0]} a; {members[1]} b[2]; u32 c, d; }} Rec;\n" if rng.random() < .15 else f"typedef struct {{ {members[0]} a; {members[1]} b; u32 c; }} Rec;\n"
    if rng.random() < .05:
        rec = rec.replace("typedef struct", "typedef struct volatile")
    rec_in_header = rng.random() < .6
    u = rng.choice(["u32"] * 9 + ["unsigned int", "s32"])
    decls = [f"{u} t;", f"{u} v;", "u32 acc;", "u32 sh;"]
    if rng.random() < .2:
        decls = [f"{u} t, v;", "u32 acc;"]
    narms = rng.randint(1, 4)
    arms = []
    for i in range(narms):
        arms.append(rng.choice(["t = x;", "t = y + 1;", "v = x;\n        t = 1;", "t = 0;", "t = x;", "t = y;", "t = x | y;", "t = 3;"] * 3 + ["foo(t);", "t = x; goto out;", "while (n) { n--; }", "t = n ? 1 : 2;", "u32 q = 1;"]))
    parts = []
    for i, a in enumerate(arms):
        cond = f"n == {i}"
        head = "if" if i == 0 else "} else if"
        parts.append(f"    {head} ({cond}) {{\n        {a}\n")
    last = rng.choice(["t = 2;", "t = x;", "v = 4;"])
    tail_open = "    } else {\n        " + last + "\n    }\n" if rng.random() < .85 else "    }\n"
    ops = []
    for _ in range(rng.randint(0, 3)):
        ops.append(f"    {rng.choice(['acc'] * 6 + ['v'])} {rng.choice(['+=', '|=', '^=', '&=', '='])} {rng.choice(['t'] * 4 + ['v', 'x', 'acc'])}{rng.choice(['', '', '', '', ' << 3', ' << 40'])};\n")
    obj = rng.choice(["r"] * 9 + ["q"])
    store = f"    {obj}{rng.choice(['->'] * 9 + ['.'])}{rng.choice(['a', 'b', 'c', 'c', 'a', 'd'])} = {rng.choice(['t', 'acc', 'acc', 'acc', 'v', 'x'])};\n"
    src = ("" if rec_in_header else rec) + "void f(Rec *r, u32 x, u32 y, s32 n) {\n" + "".join(f"    {d}\n" for d in decls) + "".join(parts) + tail_open + "".join(ops) + store + "}\n"
    if rng.random() < .1:
        src = src.replace("else {", "else if (n > 7) {", 1)
    h = (TYPEDEFS if rng.random() < .93 else "") + (rec if rec_in_header else "")
    h += rng.choice(["", "", "", "#define acc 1\n", "#define Rec int\n"])
    return [src, rng.choice(["f"] * 30 + ["nope"]), h, rng.choice(ARCHES)]


def state_source(rng):
    var = "next"
    a1 = rng.choice(["1", "2", "0x2", "9"])
    a2 = rng.choice(["7", "3", "0x8000", "7", "5"])
    st = "*((s32 *) (((char *) object) + 0x10)) = " + rng.choice(["0", "lookup(mode)", "lookup(mode)", "3 + mode", "lookup(next)"]) + ";"
    first = [f"{var} = {a1};", st]
    second = [st, f"{var} = {a2};"] if rng.random() < .8 else [f"{var} = {a2};", st]
    if rng.random() < .15:
        first = [f"{var} = {a1};"]
    off = rng.choice(["0x7a", "0x7a", "10", "0x0a"])
    return f"""void f(void *dst, void *object, int mode) {{
    {rng.choice(['s16'] * 9 + ['s32'])} next;
    if (mode == 3) {{
        {first[0]}
        {first[-1]}
    }} else {{
        {second[0]}
        {second[1]}
    }}
    *((s16 *) (((char *) dst) + {off})) = {var};
}}""", int(off, 0), [a1, a2]


def measured_args(rng):
    source, off, values = state_source(rng)
    hexoff = hex(off)
    rows = [["<", f"addiu $v0, $zero, {rng.choice(['7', '1', '0x7', '3'])}", ""],
            ["r", f"sh $v0, {rng.choice([hexoff] * 8 + ['0x7a'])}($s2)", f"sh $v1, {hexoff}($s2)"]]
    if rng.random() < .15:
        rows.pop(0)
    if rng.random() < .1:
        rows[-1][2] = rows[-1][1]
    rows[0][1] = f"addiu $v0, $zero, {rng.choice(values + values + ['4'])}"
    return [source, rng.choice(["f"] * 30 + ["g"]), rows, rng.choice(["", "", "#define lookup(x) call(x, next)", "#define s16 short"])]


def python_measured(source, name, rows, header=""):
    from decomprepair import branch_tail_distribution
    return branch_tail_distribution.measured_state_store_arms(source, name, [tuple(r) for r in rows], header)


FUNCTIONS = {"branch_tail_distribution.variants": variants_args, "branch_tail_distribution.measured_state_store_arms": measured_args}
