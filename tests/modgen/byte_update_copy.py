"""Generators for byte_update_copy: `if (c(v)) v = e; dst = v;` for narrow locals."""
from . import common


def variants(rng):
    ty = rng.choice(["u8", "u8", "u8", "s16", "u16", "s8", "unsigned char", "char", "int", "float"])
    cond = rng.choice(["i <= selected", "selected > 3", "i < limit", "selected == i"] * 3 + ["i <= selected", "selected > 3", "i < limit", "selected == i", "f(selected)", "x = selected", "i <= 3", "selected++ < 2"])
    expr = rng.choice(["i", "i + 1", "selected + 1", "w->selected", "0"])
    dst = rng.choice(["w->selected", "w->x", "*p", "a[i]"] * 4 + ["a == b", "w->y < 3"])
    braced = rng.random() < .3
    update = f"{{ selected = {expr}; }}" if braced else f"selected = {expr};"
    elsepart = rng.choice(["", "", "", "    else\n        k = 1;\n"])
    prefix = rng.choice(["", "", "", "", "", "    else\n    ", "    volatile int q;\n"])
    nested = rng.choice(["        ", "    ", "            "])
    names = rng.choice([f"{ty} selected;", f"{ty} selected, k;", f"{ty} k, selected;", f"{ty} k;", f"{ty} selected_copy, selected;"])
    src = (f"void settle(Window *w)\n{{\n    s16 i;\n    {names}\n\n    selected = w->selected;\n"
           f"{prefix}{nested}if ({cond})\n{nested}    {update}\n{elsepart}{nested}{dst} = selected;\n"
           f"{nested}{rng.choice(['', 'selected = 1;'])}\n}}\n")
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["settle"] * 12 + ["other"])]


FUNCTIONS = {"byte_update_copy.variants": variants}
