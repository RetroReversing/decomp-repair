"""Generators for pointer_relay_copy (tests/module_diff.py): the table-entry pointer loop of tests/test_pointer_relay_copy.py,
with the stored value branchy or plain, helpers that are identity wrappers or integer returns, and refusals (no declaration,
no call after the store, a name taken, the first assignment after the store)."""

RHS = ["scaled(opacity)", "(u32) (opacity * 255.0f)", "(s32)x", "opacity > 0 ? 1 : 2", "plain(opacity)", "opacity", "(u8) 3", "same(view)",
       "scaled2(opacity)", "missing(opacity)", "(unsigned short) q"]
CALLS = ["commit(view);", "commit(view, 1);", "commit(other);", "  commit(view);", "view_ok = 1;", "commit(&view);"]


def args(rng):
    ptr = rng.choice(["View *", "View  *", "struct View *", "View **", "u8 *", "View"])
    var = rng.choice(["view", "view", "obj"])
    helper = rng.choice(["same", "same", "ident", "scaled"])
    lhs = rng.choice([f"{var}->alpha", f"{helper}({var})->alpha", f"{var}->alpha", f"{helper}({var})->beta"])
    rhs = rng.choice(RHS)
    call = rng.choice(CALLS).replace("view", var)
    indent = rng.choice(["    ", "  ", "\t"])
    defs = ("inline static View *same(View *arg0)\n{\n  return arg0;\n}\n\n"
            "inline static u32 scaled(f32 arg0)\n{\n  return (u32) (arg0 * 255.0f);\n}\n\n"
            "static s32 plain(f32 a) { return 1; }\n"
            "static inline u8 scaled2(f32 a) { return a > 0 ? 1 : 0; }\n"
            "static u32 ident(u32 x) { return x; }\n")
    if rng.random() < .15:
        defs = defs.replace("(u32) (arg0 * 255.0f)", "arg0")
    decl = f"  {ptr}{var};\n" if rng.random() < .9 else ""
    assign_late = rng.random() < .1
    assign = f"{indent}{var} = gViews[i];\n"
    body = ("" if assign_late else assign) + f"{indent}if ({var} == NULL)\n{indent}{{\n{indent}  goto next;\n{indent}}}\n" \
           f"{indent}opacity = {var}->opacity;\n{indent}if (opacity < 0.0f) {{ opacity = 0.0f; }}\n" \
           f"{indent}{lhs} = {rhs};\n{indent if rng.random() > .1 else ''}{call}\n" + (assign if assign_late else "") + f"{indent}next:\n"
    extra = rng.choice(["", "", "  s32 view_entry;\n"])
    src = f"extern View *gViews[];\n{defs}\nvoid layers(void)\n{{\n{decl}  f32 opacity;\n  u32 i;\n{extra}  i = 0;\n  do\n  {{\n{body}{indent}i += 1;\n  }}\n  while (i < 6);\n}}\n"
    return [src, "layers" if rng.random() < .93 else "g"]


FUNCTIONS = {"pointer_relay_copy.variants": args}
