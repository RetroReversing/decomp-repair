"""Generators for inline_narrow_param_copy: inline an unchanged word parameter copied to a narrow unsigned local."""
from . import common


def args(rng):
    name = rng.choice(["state_fn", "func_80003000", "state_fn", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    param_specs = rng.choice([
        [("s32", "arg0")],
        [("int", "idx"), ("s32", "flag")],
        [("s32", "a"), ("int", "b"), ("s32", "c"), ("int", "d")],
        [("u32", "u"), ("s32", "val")],
    ])
    params_str = ", ".join(f"{t} {p}" for t, p in param_specs)

    narrow_decls = []
    local_names = []
    local_count = rng.choice([1, 1, 2, 3, 9])
    for i in range(local_count):
        nt = rng.choice(["u8", "u16"])
        ln = f"loc{i}" if rng.random() < 0.85 else rng.choice(["tmp", param_specs[0][1]])
        local_names.append(ln)
        if rng.random() < 0.06:
            narrow_decls.append(f"    {nt} {ln}, extra{i};")
        elif rng.random() < 0.06:
            narrow_decls.append(f"    {{ {nt} {ln}; {ln} = {param_specs[0][1]}; out = {ln}; }}")
        else:
            narrow_decls.append(f"    {nt} {ln};")

    stmts = []
    for _, p in param_specs:
        r = rng.random()
        if r < 0.04:
            stmts.append(f"    {p}++;")
        elif r < 0.08:
            stmts.append(f"    use(&{p});")
        elif r < 0.16:
            stmts.append(f"    x = a & {p}; y = a && {p};")

    for i, ln in enumerate(local_names):
        p = param_specs[i % len(param_specs)][1]
        stmts.append(f"    {ln} = {p};")
        if rng.random() < 0.2:
            stmts.append(f"    if (cond) {{\n        {ln} = {p};\n    }}")
        if rng.random() < 0.05:
            stmts.append(f"    {ln} = 1;")
        if rng.random() < 0.04:
            stmts.append(f"    use(&{ln});")
        if rng.random() < 0.9:
            stmts.append(f"    gOut += {ln};")
            if rng.random() < 0.5:
                stmts.append(f"    gNext = {ln} + 1;")

    extra_kw = ""
    if rng.random() < 0.1:
        extra_kw = rng.choice([
            "    volatile s32 v = 0;",
            '    asm("nop");',
            "    s32 inner(int k) { return k; }",
            "    __builtin_expect(1, 1);",
        ])
    shadow = ""
    if rng.random() < 0.06:
        shadow = f"    s32 {local_names[0]};"

    typedefs = "typedef unsigned char u8;\ntypedef unsigned short u16;\ntypedef int s32;\n"
    hdr = rng.choice([
        typedefs,
        typedefs,
        typedefs,
        typedefs,
        "",
        typedefs + "typedef s16 s32;\n",
        typedefs + "#define u8 unsigned char\n",
        typedefs + "#define MY_MAC 1\n",
        "#include <defs.h>\n",
        "#include_next <defs.h>\n",
        None,
    ])
    if hdr is None and rng.random() < 0.7:
        hdr = typedefs

    mac_use = "    x = MY_MAC;\n" if rng.random() < 0.05 else ""
    fn_name = "state_fn" if name == "missing" else name
    src_pre = typedefs if (hdr == "" and rng.random() < 0.6) else ""
    if rng.random() < 0.03:
        src_pre += "#define state_fn other\n"
    if rng.random() < 0.04:
        src_pre += "#define FOO \\\n  bar\n"
    src = f"{src_pre}void {fn_name}({params_str}) {{\n" + "\n".join(narrow_decls) + "\n" + shadow + "\n" + extra_kw + "\n" + mac_use + "\n".join(stmts) + "\n}\n"

    if rng.random() < 0.75:
        flags = rng.choice([None, [], ["-O1", "-G0"], ["-O2"]])
    else:
        flags = rng.choice([
            ["-DFOO=1"],
            ["-include", "x.h"],
            ["-imacros"],
            ["-Wp,-MD"],
            ["-Xpreprocessor"],
            ["@rsp"],
            [None],
        ])

    r = rng.random()
    if r < 0.15:
        src_2 = typedefs + src if typedefs not in src else src
        return [src_2, name]
    if r < 0.30:
        return [src, name, hdr]
    return [src, name, hdr, flags]


FUNCTIONS = {"inline_narrow_param_copy.variants": args}
