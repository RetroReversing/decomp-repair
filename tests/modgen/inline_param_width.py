"""Generators for inline_param_width (tests/module_diff.py): `static inline` helpers with integer parameters and returns,
called with masks, casts, literals, byte reads and other arguments, so each width test and `_bits` branch answers."""

ARGS = ["next() & 0xFF", "x & 0xFFFF", "(u8)y", "(u16) z", "5", "0x1FF", "300", "0", "(a & 255)", "((b))", "*((u8 *)p)", "*((u16 *)(p + 2))",
        "a | b & 0xFF", "a ^ 1", "c ? 1 : 2", "a, b", "x", "0xFFFFFFFF", "7u", "(w) & 3", "p[1] & 0x7F", "n >> 3", "08", "010", "000", "|",
        "a | b", "x | 3", "g(1, 2)", "(s16) q"]
TYPES = ["u32", "u16", "u8", "s32", "s16", "int", "unsigned int", "void *", "u32 *"]


def args(rng):
    helpers = []
    calls = []
    for k in range(rng.randint(1, 2)):
        fn = rng.choice(["branchAtLeast", "slot", "mask"]) + str(k)
        ret = rng.choice(["void", "u8", "s32", "u16", "int", "s16", "u32", "unsigned char"])
        params = ", ".join(f"{rng.choice(TYPES)} {rng.choice(['value', 'idx', 'n'])}{i}" for i in range(rng.randint(0, 3)))
        order = rng.choice(["static inline", "inline static", "static inline", "static"])
        if ret == "void":
            body = "{\n  if (value0 >= G) { jump(v); }\n}"
        else:
            rets = ", ".join(rng.choice(["1", "0", "0x1FF", "x & 0xFF", "300", "(u8)y"]) for _ in range(rng.randint(0, 3)))
            body = "{\n" + "".join(f"  return {r.strip()};\n" for r in rets.split(", ") if r) + "}"
        helpers.append(f"{order} {ret} {fn}({params})\n{body}\n")
        if params:
            for _ in range(rng.randint(0, 3)):
                n = len(params.split(","))
                calls.append(f"  {fn}(v, " + ", ".join(rng.choice(ARGS) for _ in range(n)) + ");")
    name = rng.choice(["f"] * 9 + ["slot0"])
    src = "\n".join(helpers) + f"\nvoid {name}(void *v)\n{{\n" + "\n".join(calls) + "\n}\n"
    return [src, name if rng.random() < .9 else "g"]


FUNCTIONS = {"inline_param_width.variants": args}
