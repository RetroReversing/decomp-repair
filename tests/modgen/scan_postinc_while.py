"""Generators for scan_postinc_while (tests/module_diff.py): rewrite sentinel scan loops."""
from . import common

NAMES = ["scan_str", "func_80004000", "missing"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 12), fn]

    n_sites = rng.randint(1, 6) if rng.random() < 0.2 else rng.randint(1, 3)
    params = []
    blocks = []
    for k in range(n_sites):
        p = f"p{k}"
        ptype = rng.choice(["u8 *", "char *", "const unsigned char *", "s16 *"])
        if rng.random() < 0.9:
            params.append(f"{ptype}{p}")
        cast = rng.choice(["", "(u8 *)", "(unsigned char *)", "(signed char *)", "(char *)", "(s16 *)"])
        ne0 = rng.choice([" != 0", ""])
        if cast:
            test = f"*{cast}{p}{ne0}"
        elif rng.random() < 0.3:
            test = f"{p}[0]{ne0}"
        else:
            test = f"*{p}{ne0}"
        step = rng.choice([f"{p} += 1;", f"{p}++;", f"++{p};", f"{p} = {p} + 1;"])
        empty_body = rng.random() < 0.25
        is_guard = rng.random() < 0.5
        rest = "" if empty_body else "\n        n += 1;\n\n\n        m += 1;"
        if rng.random() < 0.1:
            rest += "\n        if (n > 5) continue;"
        if rng.random() < 0.1:
            rest += f"\n        use({p});"

        if is_guard:
            bot_test = test if rng.random() < 0.9 else "*other != 0"
            loop = f"    if ({test}) {{\n        do {{\n            {step}{rest}\n        }} while ({bot_test});\n    }}"
        else:
            loop = f"    while ({test}) {{\n        {step}{rest}\n    }}"

        if rng.random() < 0.1:
            loop += "\n    else {\n        n = 0;\n    }"
        if rng.random() < 0.1:
            loop = f"    for (i = 0; i < 2; i++) {{\n{loop}\n    }}"
        elif rng.random() < 0.08:
            loop = f"    if (n) {loop.lstrip()}"
        blocks.append(loop)

    if rng.random() < 0.12:
        blocks.append(rng.choice(["    goto end;", "    volatile s32 v = 0;", "    asm(\"nop\");", "    take(&p0);"]))
    if rng.random() < 0.12:
        blocks.append("    after(p0);")

    def_name = "scan_str" if fn == "missing" else fn
    sig_params = ", ".join(params) if params else "void"
    src = f"s32 {def_name}({sig_params}) {{\n    s32 i = 0, n = 0, m = 0;\n" + "\n".join(blocks) + "\n    end: return n;\n}\n"
    return [src, fn]


FUNCTIONS = {"scan_postinc_while.variants": variants}
