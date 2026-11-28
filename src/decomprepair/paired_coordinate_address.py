"""Stage two real coordinate addresses on opposite sides of an O1 scope.

One MIPS KMC O1 function computed a byte-indexed pair of halfword coordinates
once for two arguments, while its target computed two addresses. Staging the
index before the base, then assigning the first pointer inside a one-shot
scope, reduced the linked diagnostic from 750 to 655. The scope is compiler-
matching scaffolding; both pointers are used for the original reads.
"""
import re

from . import integer_abi
from .csource import _blank
from .integer_repair_support import IDENT, edit, split_args, view
from .pattern_repairs import close
from .pointer_pair_repairs import pure, qualified_types

FAMILY = 'paired_coordinate_address'
LIMIT = 6
FRESH = ('__repair_coord_offset', '__repair_coord_base', '__repair_coord_x', '__repair_coord_y')


def _definitions(text):
    return {m[1]: (m[2], m[3]) for m in re.finditer(
        rf'(?m)^\s*#\s*define\s+({IDENT})(?:\(([^\n)]*)\))?[^\S\n]+([^\n]+)', text)}


def _byte_record_index(index, source, header, macros, active):
    """A byte member of one plainly declared, nonvolatile object-array macro."""
    hit = re.fullmatch(rf'\s*({IDENT})\s*\.\s*({IDENT})\s*', index)
    if not hit or hit[1] not in macros or macros[hit[1]][0] is not None:
        return False
    outer, field = hit[1], hit[2]
    if field in macros:
        return False
    obj = re.fullmatch(rf'\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*', macros[outer][1], re.I)
    if not obj or obj[1] not in macros or macros[obj[1]][0] is not None:
        return False
    if any(len(re.findall(rf'(?m)^\s*#\s*define\s+{re.escape(n)}\b', source)) != 1 for n in (outer, obj[1])):
        return False
    array = re.fullmatch(rf'\s*({IDENT})\s*', macros[obj[1]][1])
    volatile_types = qualified_types(source + '\n' + header)
    if any(re.search(rf'\b{re.escape(t)}\s+\**\s*{re.escape(obj[2])}\b', active) for t in volatile_types):
        return False
    if not array or obj[2] in macros or array[1] in macros or any(re.search(rf'(?m)^\s*#\s*define\s+{re.escape(n)}\b', header) for n in (outer, obj[1])):
        return False
    if re.search(rf'\b(?:volatile|_Atomic)\b[^;\n]*\b{re.escape(array[1])}\b', header):
        return False
    if any(re.search(rf'\b{re.escape(t)}\s+\**\s*{re.escape(array[1])}\b', header) for t in volatile_types):
        return False
    shadow = rf'\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){re.escape(array[1])}\s*(?=[;=,\[)]|$)'
    indirect = rf'\(\s*\*+\s*{re.escape(array[1])}\s*\)'
    multi = rf'\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*{re.escape(array[1])}\s*(?:[;=,\[])'
    typeof_shadow = rf'\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{re.escape(array[1])}\s*(?=[;=,\[])'
    if any(re.search(p, active) for p in (shadow, indirect, multi, typeof_shadow)):
        return False
    declaration = list(re.finditer(rf'\bextern\s+({IDENT})\s+{re.escape(array[1])}\s*\[\s*\]\s*;', source))
    if len(declaration) != 1:
        return False
    record = declaration[0][1]
    if record in macros:
        return False
    types = list(re.finditer(rf'\btypedef\s+struct\s*\{{([^{{}}]*)\}}\s*{re.escape(record)}\s*;', source, re.S))
    if len(types) != 1 or len(re.findall(rf'\bu8\s+{re.escape(field)}\s*;', types[0][1])) != 1:
        return False
    return not re.search(r'\b(?:volatile|_Atomic)\b', types[0][1])


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if ('-mgp32' not in flags or any(f.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (f.startswith('-mabi') and f not in ('-mabi=32', '-mabi=o32')) for f in flags)):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if re.search(r'(?m)^\s*#\s*(?:include(?:_next)?|import|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::', clean):
        return []
    if re.search(r'(?m)^\s*#\s*(?:include(?:_next)?|import)\b', _blank(header)):
        return []
    if any(integer_abi.scalar(t, context, 'mips') != expected for t, expected in
           (('u8', (8, False)), ('u16', (16, False)), ('u32', (32, False)), ('s32', (32, True)))):
        return []
    part = view(source, name)
    if not part:
        return []
    suffix = 1
    while any(re.search(rf'\b{n}{"_" + str(suffix) if suffix > 1 else ""}\b', context) for n in FRESH):
        suffix += 1
    names = [n + ('_' + str(suffix) if suffix > 1 else '') for n in FRESH]
    offset, base, px, py = names
    macros = _definitions(context)
    if {'u8', 'u16', 'u32', 's32'} & qualified_types(context):
        return []
    if {'u8', 'u16', 'u32', 's32', *names} & macros.keys():
        return []
    helper = re.compile(rf'\bstatic\s+inline\s+(?P<type>{IDENT})\s*\*\s*(?P<fn>{IDENT})\s*\(\s*s32\s+(?P<arg>{IDENT})\s*\)\s*\{{\s*return\s*&\s*\(\s*\(\s*(?P=type)\s*\*\s*\)\s*(?P<table>{IDENT})\s*\)\s*\[\s*(?P=arg)\s*\]\s*;\s*\}}')
    result = []
    for h in helper.finditer(clean[:part.opening]):
        typ, fn, table = h['type'], h['fn'], h['table']
        if ({typ, fn, table} & macros.keys()
                or len(re.findall(rf'\b{re.escape(fn)}\s*\([^;{{}}]*\)\s*\{{', clean[:part.opening])) != 1
                or re.search(rf'\b(?:volatile|_Atomic)\b[^;\n]*\b{re.escape(table)}\b', _blank(header))
                or any(re.search(rf'\b{re.escape(t)}\s+\**\s*{re.escape(table)}\b', _blank(header))
                       for t in qualified_types(context))):
            continue
        pair = re.compile(rf'\btypedef\s+struct\s*\{{\s*u16\s+(?P<x>{IDENT})\s*;\s*u16\s+(?P<y>{IDENT})\s*;\s*\}}\s*{re.escape(typ)}\s*;')
        types = list(pair.finditer(clean[:part.opening]))
        if len(types) != 1 or types[0]['x'] == types[0]['y']:
            continue
        if len(re.findall(rf'\bextern\s+u16\s+{re.escape(table)}\s*\[\s*\]\s*\[\s*2\s*\]\s*;', clean[:part.opening])) != 1:
            continue
        x, y = types[0]['x'], types[0]['y']
        if {x, y} & macros.keys():
            continue
        active = clean[clean.rfind('}', 0, part.opening) + 1:part.end]
        shadow = rf'\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:{re.escape(table)}|{re.escape(fn)}|u16|u32)\s*(?=[;=,\[)]|$)'
        typeof_shadow = rf'\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*(?:{re.escape(table)}|{re.escape(fn)}|u16|u32)\s*(?=[;=,\[])'
        multi = rf'\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{re.escape(table)}|{re.escape(fn)}|u16|u32)\s*(?:[;=,\[])'
        pointer_shadow = rf'\(\s*\*+\s*(?:{re.escape(table)}|{re.escape(fn)}|u16|u32)\s*\)'
        if (re.search(shadow, active) or re.search(typeof_shadow, active)
                or re.search(multi, active) or re.search(pointer_shadow, active)):
            continue
        access = re.compile(rf'\b{re.escape(fn)}\s*\(\s*(?P<index>{IDENT}\s*\.\s*{IDENT})\s*\)\s*->\s*(?P<field>{re.escape(x)}|{re.escape(y)})\b')
        for call in re.finditer(rf'(?m)^[ \t]*(?P<name>{IDENT})\s*\(', clean[part.opening + 1:part.end]):
            start = part.opening + 1 + call.start('name')
            if call['name'] in ('if', 'while', 'for', 'switch', 'return', fn) or call['name'] in macros:
                continue
            if clean[part.opening + 1:start].rstrip()[-1:] not in ('', ';', '{', '}'):
                continue
            opening = part.opening + 1 + call.end() - 1
            end = close(clean, opening, '(', ')')
            if not end or not re.match(r'\s*;', clean[end:part.end]):
                continue
            semi = end + re.match(r'\s*;', clean[end:part.end]).end()
            args = clean[opening + 1:end - 1]
            hits = list(access.finditer(args))
            if len(hits) != 2 or [a['field'] for a in hits] != [x, y] or hits[0]['index'] != hits[1]['index']:
                continue
            index = hits[0]['index']
            if not _byte_record_index(index, clean, _blank(header), macros, active) or not pure(index, macros):
                continue
            stripped = access.sub('__repair_coord_value', args)
            if not all(pure(stripped[a:b], macros) for a, b in split_args(stripped)):
                continue
            tokens = set(re.findall(IDENT, stripped))
            index_macro = re.match(IDENT, index)[0]
            if (tokens & macros.keys()) - {index_macro}:
                continue
            qualified = qualified_types(context)
            if any(re.search(rf'\b{re.escape(q)}\s+\**\s*(?:' + '|'.join(map(re.escape, tokens)) + r')\b', context) for q in qualified):
                continue
            # Reject a volatile global read in any argument, including declarations in the header.
            if any(re.search(rf'\b(?:volatile|_Atomic)\b[^;\n]*\b{re.escape(token)}\b', context) for token in tokens):
                continue
            original = source[start:semi]
            call_args = original[original.find('(') + 1:original.rfind(')')]
            replaced = edit(call_args, [(hits[0].start(), hits[0].end(), f'*{px}'),
                                        (hits[1].start(), hits[1].end(), f'{py}[1]')])
            call_text = original[:original.find('(') + 1] + replaced + original[original.rfind(')'):]
            code = (f'{{ u32 {offset}, {base}; u16 *{px}, *{py}; '
                    f'{offset} = (u32){index} * 4; {base} = (u32){table}; '
                    f'do {{ {px} = (u16 *)({offset} + {base}); }} while (0); '
                    f'{py} = (u16 *)({base} + {offset}); {call_text} }}')
            result.append((FAMILY, edit(source, [(start, semi, code)])))
            if len(result) >= LIMIT:
                return result
    return result


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
