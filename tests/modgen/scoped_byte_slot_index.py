"""Generators for scoped_byte_slot_index (tests/module_diff.py): scope byte index and slot base."""
from . import common

NAMES = ["func_80001234", "dispatch", "update_slot"]
DESTS = ["slot", "ptr", "dst"]
SLOTS = ["slots", "gSlots", "base"]
TABLES = ["gTbl", "tbl", "slots"]
BLOCKED = ["-DFOO", "-include", "-imacros", "-Wp,-MD", "-Xpreprocessor", "@resp"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 10), fn]
    n_sites = rng.randint(1, 10) if rng.random() < 0.2 else rng.randint(1, 4)
    lines = []
    for k in range(n_sites):
        dest = DESTS[0] if rng.random() < 0.5 else rng.choice(DESTS)
        slots = SLOTS[0] if rng.random() < 0.5 else rng.choice(SLOTS)
        table = rng.choice(TABLES)
        idx = rng.choice(["idx", "key", "id"])
        mask = rng.choice(["0xFFFF", "0xffff"])
        stride = rng.choice(["100", "0x64"])
        cmt = " /* c */ " if rng.random() < 0.2 else ""
        indent = rng.choice(["    ", "\t", ""])
        stmt = f"{dest} = (*({table}{cmt} + (({idx} & {mask}) * {stride})) * 4) + {slots};"
        if k == 0 and rng.random() < 0.15:
            # Same-line after `{` tests BOL anchor behavior with finditer(clean, opening+1, end).
            lines.append(f"if (cond) {{ {stmt} }}")
        else:
            lines.append(f"{indent}{stmt}")
    if rng.random() < 0.18:
        lines.append(
            rng.choice(
                [
                    "    volatile s32 x;",
                    "    _Atomic s32 x;",
                    "    asm(\"nop\");",
                    "    setjmp(env);",
                    "    longjmp(env, 1);",
                    "    s32 __repair_scoped_index = 0;",
                    "    s32 __repair_scoped_base = 0;",
                    "    #ifdef FOO\n    return;\n    #endif",
                ]
            )
        )
    def_name = fn if rng.random() < 0.94 else "other_fn"
    src = f"void {def_name}(s32 cond, s32 idx, u8 *gTbl, u32 *slots) {{\n" + "\n".join(lines) + "\n}\n"
    hdr = ""
    if rng.random() < 0.2:
        hdr = rng.choice(
            [
                "#include <stddef.h>\n",
                "#define idx 0\n",
                "#define __typeof__ typeof\n",
                f"#define {fn} other\n",
                "#define __repair_scoped_index x\n",
                "#define M \\\n    volatile\n",
                "class C {};\n",
                "a::b();\n",
            ]
        )
    args = [src, fn]
    r = rng.random()
    if r < 0.15:
        return args
    if r < 0.2:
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
        args.append([rng.choice(BLOCKED)])
    elif fr < 0.42:
        args.append(["-O1", None])
    elif fr < 0.48:
        args.append(["-DFOO", None])
    else:
        args.append(["-O1"])
    return args


FUNCTIONS = {"scoped_byte_slot_index.variants": variants}
