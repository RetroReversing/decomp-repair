"""Generators for dispatch_specialization: `switch (idx) { case K: sel = V; break; ... default: sel = V; break; }` followed by an adjacent
`out = get(sel);` with a prototype in the header, a loop bound on the index (extra fallback group), comma declarations (the
split-declaration path), and decoys (non-exhaustive switches, different selectors, an escaped destination, macros, qualified types)."""


def pick(rng, items):
    return rng.choice(items)


def function(rng):
    sel, idx = "sel", "idx"
    n = rng.randint(1, 4)
    keys = rng.sample(["0", "1", "2", "3", "5", "0x10", "7"], n)
    vals = [pick(rng, ["1", "2", "3", "0x20", "4"]) for _ in range(n + 1)]
    arms = "".join(f"case {k}: {sel} = {v}; break; " for k, v in zip(keys, vals))
    if rng.random() < .95:
        arms += f"default: {sel} = {vals[-1]}; break; "
    if rng.random() < .06:
        arms += "case 9: out2 = 1; break; "
    types = pick(rng, ["int", "int", "int", "u32", "s32", "unsigned int", "s16"])
    stype = pick(rng, ["int"] * 10 + ["u32", "s32"])
    decls = pick(rng, [f"{types} {idx}; {stype} {sel};", f"{types} {idx}; {stype} {sel}; int n;", f"{types} {idx}, i2; {stype} {sel};", f"{stype} {sel}; {types} {idx};",
                       f"{types} {idx}; {stype} {sel}; {stype} {sel}z;"])
    pre = pick(rng, [f"{idx} = k;"] * 3 + [ f"for ({idx} = 0; {idx} < 4; {idx}++) {{", f"{idx} = k; while ({idx} < 3) {{ {idx}++; }}", f"for ({idx} = 0; {idx} != 3; {idx}++) {{",
                     f"for ({idx} = 0; {idx} <= 2; {idx}++) {{"])
    loop = pre.startswith("for")
    call = pick(rng, [f"out = get({sel});"] * 8 + [f"out = get({sel}) ;", f"out = other({sel});", f"out = get({sel}, 1);", f"n = get({sel});", f"get({sel});"])
    post = pick(rng, ["", "use(out);", "", "", "", "", f"use({sel});"])
    return f"void f(int k) {{\n{decls}\n{pre}\nswitch ({idx}) {{ {arms}}}\n{call}\n{post}\n" + ("}\n" if loop else "") + "}\n"


HEADERS = ["extern int out;\nint get(int);\n"] * 14 + ["int out;\nint get(int);\n", "int out;\nu32 get(u32);\n", "int out;\nvoid get(int);\n", "int out;\nint get(int a);\n",
          "int out;\nint get(int);\nint other(int);\ntypedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\n",
          "extern int out;\ns32 get(s32);\ntypedef int s32;\ntypedef unsigned int u32;\n", "volatile int out;\nint get(int);\n", "#define sel 3\nint out;\nint get(int);\n",
          "#define NULL 0\nint out;\nint get(int);\n", "int out;\nint get(int);\n#define NULL 5\n", "", "#define idx 2\nint out;\nint get(int);\n", "typedef struct S T;\nint out;\nint get(int);\n"]
ARCHES = ["mips"] * 6 + ["ppc", "x86", "arm", "thumb", None]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = pick(rng, HEADERS)
    if "typedef" not in header and rng.random() < .6:
        header = "typedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\n" + header
    return [src, "f" if rng.random() < .97 else "g", header, pick(rng, ARCHES)]


FUNCTIONS = {"dispatch_specialization.variants": args}
