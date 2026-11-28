"""Generators for narrow_call_widen (tests/module_diff.py): widen a narrow local holding one call result."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
KINDS = ["s16", "u16", "s8", "u8"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 10), fn]
    kind = rng.choice(KINDS)
    var = rng.choice(["val", "tmp", "n", "x_1"])
    indent = rng.choice(["    ", "\t", "  ", ""])
    call_arg = rng.choice(["a", "a, b", "a /* c */", "x + 1"])
    callee = rng.choice(["helper", "get_val", "fn_80002000"])
    decl = f"{indent}{kind} {var}{rng.choice(['', ' '])};"
    assign = f"{indent}{var} = {callee}({call_arg});"
    if rng.random() < 0.1:
        # Assignment appearing before its declaration exercises the two-step splice order.
        lines = [assign, decl, f"{indent}use({var});", f"{indent}ret = {var} + 1;"]
    else:
        lines = [decl, assign]
        n_uses = rng.choice([0, 1, 2, 3])
        for i in range(n_uses):
            lines.append(f"{indent}out += {var} + {i};")
    if rng.random() < 0.18:
        lines.append(
            rng.choice(
                [
                    f"{indent}s32 {var};",
                    f"{indent}take(&{var});",
                    f"{indent}sz = sizeof({var});",
                    f"{indent}sz = __typeof__({var}) 1;",
                    f"{indent}++{var};",
                    f"{indent}{var}++;",
                    f"{indent}{var} += 1;",
                    f"{indent}if ({var} <= 2) return;",
                    f"{indent}{var} = other_call();",
                    f"{indent}asm(\"nop\");",
                    f"{indent}__asm__ volatile(\"nop\");",
                    f"{indent}_Generic({var}, int: 1);",
                    f"#define X {var}",
                ]
            )
        )
    if rng.random() < 0.2:
        k2 = rng.choice(KINDS)
        lines.extend([f"{indent}{k2} second;", f"{indent}second = cal2(z);", f"{indent}res = second + second;"])
    body = "\n".join(lines)
    pre = rng.choice(["", "/* head */\n", "void other(void) { s16 z; z = f(); return z; }\n"])
    def_name = fn if rng.random() < 0.94 else "other_fn"
    src = f"{pre}s32 {def_name}(s32 a, s32 b) {{\n{body}\n    return 0;\n}}\n"
    return [src, fn]


FUNCTIONS = {"narrow_call_widen.variants": variants}
