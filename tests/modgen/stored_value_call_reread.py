"""Generators for stored_value_call_reread (tests/module_diff.py): `obj->rec = p; memset((void *) p, 0, 0xB8); p += 0xB8;`."""
from . import common
from .wave3_m_common import func


def variants(rng):
    ind = "    "
    x = rng.choice(["p", "var_s0", "temp_v0"])
    lv = rng.choice(["obj->rec", "arr[2]", "*q", "s.field", "obj->rec ", "x->y.z", "plain", f"{x}->next", "a[b]"])
    decl = rng.choice([f"u8 *{x};", f"void *{x};", f"s32 {x};", ""])
    lines = [ind + decl] if decl else []
    lines.append(f"{ind}{x} = alloc(size);")
    lines.append(f"{ind}if ({x} != 0) {{")
    inner = ind * 2
    lines.append(f"{inner}{lv} = {x};")
    cast = rng.choice(["", "(void *) ", "(u8 *)"])
    call = rng.choice([f"memset({cast}{x}, 0, 0xB8);", f"foo({x});", f"foo({x}, {x});", f"if ({x}) bar({x});", f"bar({cast}{x});", f"call({cast}{x}, 1, 2)", f"return({x});"])
    lines.append(f"{inner}{call}")
    if rng.random() < .3:
        lines.append(f"{inner}{rng.choice(['rec = obj->rec;', 'y = 1;'])}")
    step = rng.choice([f"{x} += 0xB8;", f"{x} -= 8;", f"{x} = {x} + 4;", f"{x} = {x} - 4;", f"{x} *= 2;", f"{x} += {x};", f"{x}++;", f"{x} = 3;"])
    lines.append(inner + step)
    if rng.random() < .3:
        lines.append(f"{inner}z->f = {x};")
    lines.append(f"{ind}}}")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [func(rng, "\n".join(lines)), name]


FUNCTIONS = {"stored_value_call_reread.variants": variants}
