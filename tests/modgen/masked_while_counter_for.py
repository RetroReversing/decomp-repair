"""Generators for masked_while_counter_for (tests/module_diff.py): m2c `while (1)` loops over a masked word counter."""


def helper(rng):
    return rng.choice(["", "", "s32 mask8(s32 v) { return v & 0xFF; }\n", "s32 mask8(s32 v) { return v & 255; }\n", "u32 low(u32 v) { return v & 0xFFFF; }\n",
                       "s32 mask8(s32 v) { return v & 010; }\n"])


def variant(rng):
    mask = rng.choice(["0xFF", "0xFF", "0xff", "255", "0xFFFF", "65535", "0xF", "0x0FF"])
    bound = rng.choice(["6", "6", "0x10", "0", "300", "070", "9"])
    c = "i"
    kind = rng.choice([0, 0, 1, 2, 3])
    m = {0: f"({c} & {mask})", 1: f"(u32) ({c} & {mask})", 2: f"mask8({c})", 3: f"((s32) ({c} & {mask}))"}[kind]
    cast = rng.choice(["", "(u32) ", "(s32) "])
    test = f"{cast}{m} >= {bound}" if rng.random() < .9 else f"{c} >= {bound}"
    head = rng.choice([f"        x = {m};\n", f"        x = {c} & {mask};\n", "", "        x = 1;\n"])
    use = rng.choice(["T[x]", f"T[{m}]", "T[i]", f"T[{c} & {mask}]"])
    brk = rng.choice(["if (%s == 0) break;" % use, "if (%s == 0) { break; }" % use, "if (%s == 0) continue;" % use, "foo(%s);" % use])
    stop = rng.choice(["break;", "{ break; }", "return;"])
    inc = rng.choice(["i++;", "i++;", "i += 1;"])
    after = rng.choice(["if (x < 3) { foo(); }", "if (x >= 2) { foo(); }", "if (x < 9) {foo();}", "bar(x);", "if (i < 3) foo();", "x = 0;", ""])
    decl = rng.choice(["    u32 i;\n    s32 x;\n", "    s32 i;\n    u32 x;\n", "    int i;\n    int x;\n", "    s32 i;\n", "    s32 x;\n"])
    init = rng.choice(["    i = 0;\n", "    i = 0;\n", "    i = 1;\n", "    k = 0;\n"])
    return f"{decl}{init}    while (1) {{\n{head}        {brk}\n        {inc}\n        if ({test}) {stop}\n    }}\n    {after}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    body = variant(rng)
    if rng.random() < .15:
        body += variant(rng).replace("    s32 i;\n", "").replace("    u32 i;\n", "")
    src = helper(rng) + f"void {name}(void) {{\n{body}}}\n"
    return [src, rng.choice([name] * 15 + ["nope"])]


FUNCTIONS = {"masked_while_counter_for.variants": args}
