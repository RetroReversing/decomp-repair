"""Generators for expanded_field_record_view (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["fade_node", "func_80014000", "list_step"]
PERTURB = [None] * 10 + [
    "u8_cast", "s8_cast", "ptr_member", "nested_ptr", "nested_add_invalid",
    "two_bases_compatible", "two_bases_incompatible", "many_bases", "unaligned_offset",
    "overlap_offset", "unknown_type", "tag_collision_base", "tag_collision_shared",
    "unclosed_paren", "no_sum", "octal_offset", "octal_in_invalid_base", "huge_offset",
    "missing", "extra_parens", "multiline_sum",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    cast = "(char *)"
    if p == "u8_cast":
        cast = "(u8 *)"
    elif p == "s8_cast":
        cast = "(s8 *)"

    if p == "many_bases":
        stmts = "\n".join(f"    x += (*(s32 *)({cast}p{i} + 0x4));" for i in range(10))
        return f"void {name}(void) {{\n{stmts}\n}}\n"

    if p == "two_bases_compatible":
        return (
            f"void {name}(void *a, void *b) {{\n"
            f"    (*(s16 *)({cast}a + 0x4)) = (*(s16 *)({cast}b + 0x4));\n"
            f"    (*(s32 *)({cast}a + 0x8)) = 1;\n"
            f"}}\n"
        )
    if p == "two_bases_incompatible":
        return (
            f"void {name}(void *a, void *b) {{\n"
            f"    (*(s16 *)({cast}a + 0x4)) = (*(s32 *)({cast}b + 0x4));\n"
            f"}}\n"
        )
    if p == "ptr_member":
        return f"void {name}(void *p) {{\n    (*(s32 **)({cast}p + 0x8)) = 0;\n}}\n"
    if p == "nested_ptr":
        return (
            f"void {name}(void *p) {{\n"
            f"    (*(s32 *)({cast}(*(s32 **)({cast}p + 0x4)) + 0x8)) = 1;\n"
            f"}}\n"
        )
    if p == "nested_add_invalid":
        return (
            f"void {name}(void *p) {{\n"
            f"    (*(s32 *)({cast}((*(s32 *)({cast}p + 4)) + 1) + 8)) = 1;\n"
            f"}}\n"
        )
    if p == "unaligned_offset":
        return f"void {name}(void *p) {{\n    (*(s32 *)({cast}p + 2)) = 1;\n}}\n"
    if p == "overlap_offset":
        return (
            f"void {name}(void *p) {{\n"
            f"    (*(s32 *)({cast}p + 0)) = 1;\n"
            f"    (*(s16 *)({cast}p + 2)) = 2;\n"
            f"}}\n"
        )
    if p == "unknown_type":
        return f"void {name}(void *p) {{\n    (*(Foo *)({cast}p + 0)) = 1;\n}}\n"
    if p == "tag_collision_base":
        return (
            f"typedef int Rec_{name}_p;\n"
            f"void {name}(void *p) {{\n    (*(s32 *)({cast}p + 4)) = 1;\n}}\n"
        )
    if p == "tag_collision_shared":
        return (
            f"typedef int Rec_{name};\n"
            f"void {name}(void *a, void *b) {{\n"
            f"    (*(s32 *)({cast}a + 4)) = (*(s32 *)({cast}b + 4));\n"
            f"}}\n"
        )
    if p == "unclosed_paren":
        return f"void {name}(void *p) {{\n    (*(s32 *)({cast}p + 4) = 1;\n}}\n"
    if p == "no_sum":
        return f"void {name}(void *p) {{\n    (*(s32 *)(p)) = 1;\n}}\n"
    if p == "octal_offset":
        return f"void {name}(void *p) {{\n    (*(s32 *)({cast}p + 010)) = 1;\n}}\n"
    if p == "octal_in_invalid_base":
        return f"void {name}(void *p) {{\n    (*(s32 *)({cast}(p + 1) + 010)) = 1;\n}}\n"
    if p == "huge_offset":
        return f"void {name}(void *p) {{\n    (*(s32 *)({cast}p + 9999999999999999999999999999999999999999)) = 1;\n}}\n"
    if p == "extra_parens":
        return f"void {name}(void *p) {{\n    (*(s16 *)({cast}(((p))) + 0x6A)) = 1;\n}}\n"
    if p == "multiline_sum":
        return f"void {name}(void *p) {{\n    (*(s16 *)({cast}p\n        + 0x6A)) = 1;\n}}\n"

    return (
        f"void {name}(void *arg0) {{\n"
        f"    (*(s16 *)({cast}(arg0) + 0x6A)) = 1;\n"
        f"    (*(s32 *)({cast}(arg0) + 0x70)) = 2;\n"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"expanded_field_record_view.variants": args}
