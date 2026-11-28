"""Generators for unsigned_byte_equality (tests/module_diff.py): cast signed extern byte table reads to u8."""
from . import common

NAMES = ["func_80001234", "step_state", "handler"]
TABLES = ["gTable", "sBytes", "D_80004000"]
INDEXES = ["idx", "i", "state"]
VALUES = ["0", "2", "127", "128", "0x10", "0x7F", "0x80", "010", "000000127", "9999999999999999999999999999999999999999"]
OPS = ["==", "!="]
BLOCKED = ["-DFOO", "-include", "-imacros", "-Wp,-MD", "-Xpreprocessor", "@resp"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 10), fn]
    tbl = rng.choice(TABLES)
    idx = rng.choice(INDEXES)
    n_sites = rng.randint(1, 14) if rng.random() < 0.15 else rng.randint(1, 3)
    checks = []
    for _ in range(n_sites):
        t_cur = tbl if rng.random() < 0.85 else "other_tbl"
        off = rng.choice(["0", "4", "0x10", "0X1F"])
        val = rng.choice(VALUES)
        op = rng.choice(OPS)
        checks.append(f"    if (*({t_cur} + {off} + {idx}) {op} {val}) {{ return 1; }}")
    shadow = ""
    if rng.random() < 0.15:
        shadow = rng.choice([f"    s8 {tbl};\n", f"    char *{tbl} = 0;\n", "    #ifdef FOO\n    return 0;\n    #endif\n"])
    decl_in_src = rng.random() < 0.6
    ext_decl = rng.choice(
        [
            f"extern char {tbl}[];\n",
            f"extern signed char {tbl}[];\n",
            f"extern u8 {tbl}[];\n",
            f"/* extern char {tbl}[]; */\n",
        ]
    )
    src_pre = ext_decl if decl_in_src else ""
    sig_param = f"s8 {tbl}" if rng.random() < 0.08 else "s32 idx, s32 i, s32 state"
    def_name = fn if rng.random() < 0.94 else "other_fn"
    src = f"{src_pre}s32 {def_name}({sig_param}) {{\n{shadow}" + "\n".join(checks) + "\n    return 0;\n}\n"
    if rng.random() < 0.06:
        src = "class Foo {};\n" + src
    hdr = "" if decl_in_src else ext_decl
    if rng.random() < 0.2:
        hdr += rng.choice(
            [
                f"#define {tbl} 1\n",
                f"#define {idx} 1\n",
                f"#define {fn} 1\n",
                "#define if 1\n",
                "#define unsigned 1\n",
                "#define char 1\n",
                f"#define M \\\n    {tbl}\n",
                '#include "game.h"\n',
                "namespace ns { int x; }\n",
            ]
        )
    args = [src, fn]
    r = rng.random()
    if r < 0.15:
        return args
    if r < 0.22:
        args.append(None)
        if rng.random() < 0.5:
            args.append(["-DFOO"])
        return args
    args.append(hdr)
    if rng.random() < 0.25:
        return args
    fr = rng.random()
    if fr < 0.15:
        args.append(None)
    elif fr < 0.35:
        args.append([rng.choice(BLOCKED), "-O1"])
    elif fr < 0.42:
        args.append(["-O1", None])
    elif fr < 0.48:
        args.append(["-DFOO", None])
    else:
        args.append(["-O1", "-G0"])
    return args


FUNCTIONS = {"unsigned_byte_equality.variants": variants}
