"""Generators for call_sum_address_split: call + constant split across an address assignment."""
from . import common


def _pair(rng, ptr, addr, tgt, call, tail, order, sep_indent):
    s_addr = f"{ptr} = {addr};"
    s_sum = f"{tgt} = {call} {tail};"
    if order == 0:
        return f"{s_addr}{sep_indent}{s_sum}"
    return f"{s_sum}{sep_indent}{s_addr}"


def args(rng):
    name = rng.choice(["func_80001000", "update_proj", "step", "other"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    ptrs = ["table", "ptr", "dst", "p"]
    tgts = ["heading", "val", "res", "y"]
    addrs = ["records", "&gState", "& gState", "items[0]", "items[0x10U]", "items[4]"]
    calls = [
        "angle(x, y)",
        "angle(/* c */ x, y)",
        "compute(sub(a, b), c)",
        "foo(a) + bar(b)",
        "sizeof(x)",
        "if(x)",
        "while(x)",
        "step(table, z)",
        "step(ptr, z)",
    ]
    tails = ["+ 0x800", "- 4", "+10U", "- 0x20", "+ 1"]

    count = rng.choice([1, 1, 2, 3, 7, 14])
    body_lines = []
    if rng.random() < 0.25:
        body_lines.append("    s32 call_result;")
    if rng.random() < 0.12:
        body_lines.append("    s32 call_result_;")

    for i in range(count):
        ptr = rng.choice(ptrs)
        tgt = rng.choice(tgts) if rng.random() > 0.08 else ptr
        addr = rng.choice(addrs)
        if rng.random() < 0.08:
            addr = f"{ptr}[0]"
        elif rng.random() < 0.08:
            addr = f"{tgt}"
        call = rng.choice(calls)
        tail = rng.choice(tails)
        order = rng.choice([0, 1])
        sep = rng.choice(["\n    ", " ", "\n\t"])
        prefix = rng.choice(["    ", "\t", "    x = 0; ", "    if (c) ", "    if (c) { x = 1; } "])
        if i == 0 and rng.random() < 0.25:
            prefix = "    "
        body_lines.append(prefix + _pair(rng, ptr, addr, tgt, call, tail, order, sep))
        if prefix.strip().startswith("if (c) {"):
            pass

    open_ws = rng.choice(["\n", "\n    ", " /* hdr */ "])
    extra = ""
    if rng.random() < 0.06:
        extra = "    #define BAD 1\n"
    fn_name = "func_80001000" if name == "other" else name
    prefix_cpp = "class Foo {};\n" if rng.random() < 0.04 else ""
    src = f"{prefix_cpp}void {fn_name}(s32 x, s32 y) {{{open_ws}{extra}" + "\n".join(body_lines) + "\n}\n"
    return [src, name]


FUNCTIONS = {"call_sum_address_split.variants": args}
