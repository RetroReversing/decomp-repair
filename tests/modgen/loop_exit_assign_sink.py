"""Generators for loop_exit_assign_sink (tests/module_diff.py): sink loop-head copy after loop."""
from . import common

NAMES = ["walk_mesh", "func_80003000", "missing"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 12), fn]

    n_loops = rng.randint(1, 8) if rng.random() < 0.2 else rng.randint(1, 3)
    decls = ["    u8 *cursor;", "    s32 k;", "    s32 n;"]
    loops = []
    for i in range(n_loops):
        var = f"next{i}"
        if rng.random() < 0.92:
            decls.append(f"    u8 *{var};")
        if rng.random() < 0.06:
            loops.append(f"    take(&{var});")
        elif rng.random() < 0.08:
            loops.append(f"    if (cond && {var}) {{}}")

        loop_head = rng.choice(["for (;;)", "while (1)"])
        val = rng.choice(
            [
                "cursor",
                "(u8 *) cursor",
                "(u8 *) cursor + 8",
                "(s32)(u8 *) cursor - 0x10",
                "cursor + n",
                "foo()",
            ]
        )
        cond = rng.choice(["k >= n", "k >= n", "k >= n", "k++ >= n", "check(k)", f"{var} == 0"])
        exit_kind = rng.choice(["break;", "{ break; }", f"goto done{i};", f"{{ goto done{i}; }}"])
        rest_parts = ["        k += 1;"]
        r_rest = rng.random()
        if r_rest < 0.12:
            rest_parts.append("        for (k = 0; k < 2; k++) { if (k) break; }")
        elif r_rest < 0.22:
            rest_parts.append("        switch (k) { case 0: break; }")
        elif r_rest < 0.28:
            rest_parts.append("        if (k < 0) break;")
        elif r_rest < 0.34:
            rest_parts.append("        return;")
        elif r_rest < 0.42:
            rest_parts.append("        goto inner;\n        inner: k++;")
        elif r_rest < 0.48:
            rest_parts.append("        goto outside;")
        elif r_rest < 0.54:
            rest_parts.append(f"        use({var});")

        indent = rng.choice(["    ", "\t"])
        inline = rng.random() < 0.2
        if inline:
            head_stmt = f" {var} = {val}; if ({cond}) {exit_kind}"
        else:
            head_stmt = f"\n{indent}    {var} = {val};\n{indent}    if ({cond}) {exit_kind}"

        block = f"{indent}{loop_head} {{{head_stmt}\n" + "\n".join(rest_parts) + f"\n{indent}}}"
        if "goto done" in exit_kind:
            if rng.random() < 0.85:
                block += f"\n{indent}done{i}:"
            if rng.random() < 0.1:
                block += f"\n{indent}if (0) goto done{i};"
        loops.append(block)

    def_name = "walk_mesh" if fn == "missing" else fn
    src = f"void {def_name}(s32 cond) {{\n" + "\n".join(decls) + "\n" + "\n".join(loops) + "\n    outside: return;\n}\n"
    return [src, fn]


FUNCTIONS = {"loop_exit_assign_sink.variants": variants}
