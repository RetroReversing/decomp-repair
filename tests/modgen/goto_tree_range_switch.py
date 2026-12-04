"""Generators for goto_tree_range_switch (tests/module_diff.py): the colour ladder of tests/test_goto_tree_range_switch.py, with
thresholds, comparison operators, constants and jump targets varied. The shared tails are kept distinct in length so the
Python's set-order tie-break (`max(set(keys), ...)`) never decides."""
import random

TEMPLATE = '''void {name}(s32 *out, s32 v) {{
    s32 r;
    s32 g;

    if (v {op1} {t3}) {{
        if (v {op2} {t2}) {{
            r = {c1};
            if (v {op3} {t1}) {{
                r = {c2};
                if (v {op4} {t0}) {{
                    g = {c3};
                    goto {j1};
                }}
                goto {bad};
            }}
            g = {c4};
            goto {j2};
        }}
        r = {c5};
        g = {c6};
        goto join;
    }}
    r = 0x50;
    if (v {op5} {t5}) {{
        g = 0;
join:
        if (!(flags & 1)) {{
            g = 1;
        }}
        *out = r | g;
        return;
    }}
bad:
    report(v);
}}
'''


def hexn(n):
    return rng_hex(n)


def rng_hex(n):
    return f"0x{n:X}"


def args(rng):
    ts = sorted(rng.sample(range(0, 0x120), 6)) if rng.random() < .93 else [rng.randrange(0, 0x120) for _ in range(6)]
    if rng.random() < .5:
        ts = [0, 0x78, 0x8C, 0xA0, 0x100, 0x100]
        ts = [t if t < 10 else t for t in ts]
    ops = ["<", "<", "<", "<=", ">=", ">", "==", "!="]
    def op():
        return rng.choice(["<"] * 12 + ops)
    cs_ = [rng.choice(["0xC8", "0xFF", "0xA0", "0x50", "0", "1", "-1", "0x10", "010"] if rng.random() < .06 else ["0xC8", "0xFF", "0xA0", "0x50", "0", "1", "-1", "0x10"]) for _ in range(6)]
    t = {f"t{i}": (rng_hex(ts[i]) if ts[i] >= 10 or rng.random() < .5 else str(ts[i])) for i in range(6)}
    t["t0"] = rng.choice(["0", t["t0"]]) if rng.random() < .7 else t["t0"]
    src = TEMPLATE.format(name="draw", op1="<", op2="<", op3="<", op4=rng.choice([">="] * 8 + ["<", ">", "!="]), op5="<",
                          c1=cs_[0], c2=cs_[1], c3=cs_[2], c4=cs_[3], c5=cs_[4], c6=cs_[5],
                          j1=rng.choice(["join"] * 15 + ["bad", "missing"]), j2=rng.choice(["join"] * 15 + ["bad"]), bad=rng.choice(["bad"] * 15 + ["join", "missing"]), **t)
    if rng.random() < .1:
        src = src.replace("op", "op").replace("v <", "v " + op(), 1)
    if rng.random() < .05:
        src = src.replace("r = 0xA0;", rng.choice(["while (r) { r--; }", "r = 0xA0; /* c */", "if (x) { r = 1; }", "r = r + 1;"]))
    if rng.random() < .04:
        src = src.replace("void draw", "s32 draw")
    if rng.random() < .04:
        src = src.replace("return;\n    }\nbad:", "}\nbad:")
    if rng.random() < .03:
        src = src.replace("goto", "go to", 2)
    return [src, rng.choice(["draw"] * 30 + ["missing"])]


FUNCTIONS = {"goto_tree_range_switch.variants": args}
