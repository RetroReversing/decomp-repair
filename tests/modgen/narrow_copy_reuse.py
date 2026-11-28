"""Generators for narrow_copy_reuse (tests/module_diff.py): `v = (u8) x;` with reassignments, guards and masked uses."""
from . import common

XS = ["x", "arg0", "temp_s0"]
VS = ["v", "byte", "temp_u8"]


def source(rng):
    v, x = rng.choice(VS), rng.choice(XS)
    ind = rng.choice(["    ", "  ", "\t"])
    lines = [f"u8 {v};" if rng.random() < .93 else f"u16 {v};"]
    lines.append(f"{v} = ({rng.choice(['u8', 'unsigned char', 'u8', 's8'])}) {x};")
    if rng.random() < .1:
        lines.append(f"{x} = 1;")
    if rng.random() < .05:
        lines.append(f"{x} = 2;")
    items = [f"{v} = {x} & 0xFF;", f"{v} = (u32) {x} & 0xFF;", f"{v} = ({x} & 0xFF);", f"{v} = (unsigned int) ({x} & 0xff);",
             f"if ({v}) {{ g(); }}", f"if (!{v}) {{ g(); }}", f"if ( ! {v} ) g();", f"h(({x} & 0xFF));", f"y = ({x} & 0xFF) + 1;", f"if (({x} & 0xFF)) {{ g(); }}",
             f"arr[({x} & 0xFF)] = 1;", f"return ({x} & 0xFF);", f"z = f(({x} & 0xFF), 1);", f"p = &{x};", f"q = r & {x};", f"{x} & 0xFF;",
             f"while (({x} & 0xFF)) {{ g(); }}", f"{v} = {x} & 0xFF; "]
    for _ in range(rng.randint(1, 5)):
        lines.append(rng.choice(items))
    body = ("\n" + ind).join(lines)
    return "void f(u32 " + x + ") {\n" + ind + body + "\n}\n" + (common.c_text(rng, 2) if rng.random() < .1 else "")


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"narrow_copy_reuse.variants": variants}
