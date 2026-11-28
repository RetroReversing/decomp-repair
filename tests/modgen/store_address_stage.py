"""Generators for store_address_stage: m2c-style `*(s32 *) (((char *) ((ch * 4) + entity)) + 0xF80) = (h << 16) | ((b2 << 8) | b3);`."""


def value(rng):
    return rng.choice(["(h << 16) | ((b2 << 8) | b3)", "(s32) (h | (b | (c | d)))", "(u8) ((a | b) | c)", "x", "a || (b | c)", "(a | (b))", "a | b", "(s16) ((a | (b | c)) | d)"])


def args(rng):
    ind = "    "
    body = []
    for _ in range(rng.randint(0, 3)):
        body.append(rng.choice(["h = f(x);", "b2 = *p;", "ch = 1;", "x++;", "entity += 4;", "b3 = 2;"]))
    addr = rng.choice(["(ch * 4) + entity", "entity", "ch + entity", "(ch * 4)", "p + ch", "(entity + ch)"])
    t = rng.choice(["s32", "u8", "s16", "int", "char"])
    off = rng.choice(["0xF80", "4", "0"])
    store = f"*(({t} *) (((char *) ({addr})) + {off})) = {value(rng)};"
    stmts = body + [store]
    if rng.random() < .8:
        inner = ("\n" + ind * 2).join(stmts)
        code = f"{ind}if (k) {{\n{ind*2}{inner}\n{ind}}}"
    else:
        code = ind + ("\n" + ind).join(stmts)
    decl = rng.choice([f"{ind}s32 h;\n{ind}s32 b2;\n", f"{ind}int h;\n", ""])
    src = "void func_80001(int k) {\n" + decl + code + "\n}\n"
    if rng.random() < .05:
        src = src.replace("h;", "store_address;", 1)
    if rng.random() < .05:
        src += "#define X 1\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


def left(rng):
    return [value(rng)]


FUNCTIONS = {"store_address_stage.variants": args, "store_address_stage.left_associate": left}
