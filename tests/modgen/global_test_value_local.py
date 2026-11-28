"""Generators for global_test_value_local: global tested and then set, cached in a block-scoped local."""
from . import common


def args(rng):
    name = rng.choice(["func_80002000", "tick", "update", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    globals_pool = ["busy", "gFlag", "state_0", "mode"]
    types_pool = [
        "s32",
        "u32",
        "unsigned int",
        "signed short",
        "S32",
        "BOOL",
        "volatile s32",
        "s32 *",
    ]
    ops = ["==", "!=", "<=", ">=", "<", ">"]
    vals = ["0", "1", "-1", "0x10", "0XFF", "5u", "7U", "-0x4u"]

    decls = []
    chosen_globals = rng.sample(globals_pool, rng.randint(1, 4))
    if rng.random() < 0.3:
        decls.append(f"extern {rng.choice(types_pool)} {chosen_globals[0]}, {', '.join(chosen_globals[1:]) or 'extra'};")
    else:
        for g in chosen_globals:
            if rng.random() < 0.85:
                decls.append(f"extern {rng.choice(types_pool)} {g};")

    header_decls = []
    source_decls = []
    for d in decls:
        if rng.random() < 0.5:
            header_decls.append(d)
        else:
            source_decls.append(d)

    site_count = rng.choice([0, 1, 2, 3, 5, 6, 7, 8])
    body = []
    if rng.random() < 0.25:
        body.append("    s32 previous_value0 = 0;")
    if rng.random() < 0.15:
        body.append("    /* previous_value1 */")

    for i in range(site_count):
        g = rng.choice(chosen_globals)
        op = rng.choice(ops)
        val = rng.choice(vals)
        indent = rng.choice(["    ", "\t", "        "])
        inner_stmt = rng.choice([
            f"{indent}    started = {i};\n{indent}    other = 1;",
            f"{indent}    /* comment */ started = {i};",
            f"{indent}    if ({g} == 0) {{\n{indent}        x = 1;\n{indent}    }}\n{indent}    {g} = 2;",
        ])
        latch = rng.choice([
            f"{indent}{g} = 1;",
            f"{indent}{g} = x + {i};",
            f"{indent}{g} == 1;",
            f"{indent}other = 1;",
        ] * 2 + [f"{indent}{g} = 1;"])
        body.append(f"{indent}if ({g} {op} {val}) {{\n{inner_stmt}\n{indent}}}\n{latch}")

    fn_name = "func_80002000" if name == "missing" else name
    src = "\n".join(source_decls) + f"\nvoid {fn_name}(s32 x) {{\n" + "\n".join(body) + "\n}\n"
    hdr = "\n".join(header_decls)

    mode = rng.random()
    if mode < 0.2:
        return [src, name]
    if mode < 0.23:
        return [src, name, None]
    return [src, name, hdr]


FUNCTIONS = {"global_test_value_local.variants": args}
