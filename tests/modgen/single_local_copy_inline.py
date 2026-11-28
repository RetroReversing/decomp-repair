"""Generators for single_local_copy_inline: inline single-use scalar local copies."""
from . import common

NAMES = ["func_80001234", "scan", "handler"]


def source(rng, name):
    lines = []
    if rng.random() < 0.15:
        lines.append(rng.choice([
            "#define copy 1",
            "#define origin 1",
            "#define MULTI \\\n    copy",
            "#define UNUSED 1",
        ]))
    lines.append(f"s32 {name}(s32 n, s32 param) {{")
    lines.append("    s32 i;")
    n_pairs = rng.randint(1, 14)
    for k in range(n_pairs):
        orig = f"orig{k}" if k > 0 else "i"
        cp = f"cp{k}"
        t_orig = rng.choice(["s32", "s32", "s32", "u32", "s16"])
        t_cp = "s32"
        if k > 0:
            lines.append(f"    {t_orig} {orig};")
        lines.append(f"    {t_cp} {cp};")
        mode = rng.random()
        copy_stmt = f"    {cp} = {orig};"
        if mode < 0.08:
            copy_stmt = f"    if (n) {cp} = {orig};"
        elif mode < 0.16:
            copy_stmt = f"    if (n) {{ {cp} = {orig}; }}"
        elif mode < 0.22:
            copy_stmt = f"    {cp} = param;"
        elif mode < 0.28:
            copy_stmt = f"    {cp} = {cp};"
        lines.append(copy_stmt)

        between = rng.choice([
            "",
            "    for (i = 0; i < n; i++) {",
            f"    {orig} == 0;",
            f"    {orig}++;",
            f"    ++{orig};",
            f"    {orig} += 1;",
            f"    {orig} <<= 1;",
            f"    {orig} = 0;",
            "    goto out;",
            "    case 1:",
            "    default:",
            "    asm(\"nop\");",
            "    volatile int v;",
            "    next:",
            "    r = n ? 1 : 2;",
            "    ++",
        ])
        if between:
            lines.append(between)
        use_tail = rng.choice([" == n)", " == n)", "++", " = 1", " += 2"])
        lines.append(f"    if ({cp}{use_tail} return 1;")
        if mode >= 0.08 and rng.random() < 0.12:
            lines.append(f"    r = {cp};")  # extra hit (4 hits)
        if between == "    for (i = 0; i < n; i++) {":
            lines.append("    }")
    if rng.random() < 0.1:
        lines.append("    foo(&orig0);")
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("    return 0;\n}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.5:
        a.append(rng.choice(["", "#define cp0 1", "#define UNUSED \\\n 1", None]))
    return a


FUNCTIONS = {"single_local_copy_inline.variants": args}
