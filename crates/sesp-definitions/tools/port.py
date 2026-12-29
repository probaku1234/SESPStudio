# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Turn SSEEdit's Skyrim record definitions into `src/ported.rs`.

    python3 -I port.py <folder with the two .pas files> <commit> <output.rs>

The .pas files are only read, never run. What cannot be converted safely is kept as a
name with `Data::Unknown`, so the app shows its bytes.
"""
import collections, re, sys

TOKEN = re.compile(r"""(?P<skip>\s+|//[^\n]*|\{[^}]*\}|\(\*.*?\*\))
 |(?P<str>(?:'(?:[^'\n]|'')*'|\#\d+)+)|(?P<num>\$[0-9A-Fa-f]+|\d+(?:\.\d+)?)
 |(?P<id>[A-Za-z_]\w*)|(?P<op>:=|<=|>=|<>|\.\.|.)""", re.X | re.S)

def tokens(text):
    return [(m.lastgroup, m.group()) for m in TOKEN.finditer(text) if m.lastgroup != "skip"]

class Bad(Exception):
    pass

class Parser:
    def __init__(self, toks, at):
        self.t, self.i = toks, at
    def peek(self):
        return self.t[self.i][1] if self.i < len(self.t) else ""
    def take(self, want=None):
        kind, value = self.t[self.i]
        if want and value != want:
            raise Bad(f"expected {want}, got {value}")
        self.i += 1
        return kind, value
    def sequence(self, end):
        items = []
        while self.peek() != end:
            items.append(self.expr())
            if self.peek() == ",":
                self.take()
            elif self.peek() != end:
                raise Bad("unexpected " + self.peek())
        self.take(end)
        return items
    def expr(self):
        left = self.primary()
        while self.peek().lower() in ("+", "-", "*", "/", "in", "and", "or", "=", "<>", "<", ">", "<=", ">=", "as", ".."):
            op = self.take()[1].lower()
            right = self.primary()
            left = left if op == "as" else ("op", op, left, right)
        return left
    def function(self):
        """Skip an inline function: what it does while editing is not converted."""
        depth, opened = 0, False
        while not opened or depth:
            word = self.take()[1].lower()
            if word in ("begin", "case", "try", "asm") and (opened or word == "begin"):
                depth, opened = depth + 1, True
            elif word == "end" and opened:
                depth -= 1
        return ("id", "nil")
    def primary(self):
        kind, value = self.take()
        if value.lower() in ("function", "procedure"):
            node = self.function()
        elif kind == "str":
            node = ("str", "".join(p[1:-1].replace("''", "'") for p in re.findall(r"'(?:[^']|'')*'", value)))
        elif kind == "num":
            node = ("num", int(value[1:], 16) if value[0] == "$" else float(value) if "." in value else int(value))
        elif value == "[":
            node = ("list", self.sequence("]"))
        elif value == "(":
            node = ("list", self.sequence(")"))
        elif value in ("-", "@") or value.lower() == "not":
            node = ("op", value, self.primary(), None)
        elif kind == "id":
            node = ("id", value)
        else:
            raise Bad("unexpected " + value)
        while True:
            if self.peek() == "(":
                self.take()
                node = ("call", node, self.sequence(")"))
            elif self.peek() == "[":
                self.take()
                node = ("index", node, self.sequence("]"))
            elif self.peek() == ".":
                self.take()
                node = ("dot", node, self.take()[1])
            else:
                return node

folder, commit, output = sys.argv[1:4]
variables, records, problems = {}, {}, collections.Counter()
for name in ("wbDefinitionsCommon.pas", "wbDefinitionsTES5.pas"):
    toks = tokens(open(f"{folder}/{name}", encoding="utf-8-sig", errors="replace").read())
    for i, (kind, value) in enumerate(toks):
        if kind == "id" and value.startswith("wb") and i + 1 < len(toks) and toks[i + 1][1] == ":=":
            try:
                variables.setdefault(value.lower(), []).append(Parser(toks, i + 2).expr())
            except (Bad, IndexError):
                pass
        if value in ("RegisterRecordDef", "RegisterRefRecordDef", "ReferenceRecord") and toks[i + 1][1] == "(":
            try:
                call = Parser(toks, i).expr()
            except (Bad, IndexError) as error:
                problems[f"unreadable record {toks[i + 2][1]}: {error}"] += 1
                continue
            # Drop what is chained after the definition, such as .IncludeFlag(...).
            while call[0] == "dot" or (call[0] == "call" and call[1][0] == "dot"):
                call = call[1] if call[0] == "dot" else call[1][1]
            args = call[2]
            if args[0][0] == "id" and re.fullmatch(r"[A-Z_0-9]{4}|aSignature", args[0][1]):
                records[args[0][1]] = (value, args)

shared = records.pop("aSignature", None)
if shared:
    for sig, (how, args) in list(records.items()):
        if how == "ReferenceRecord":
            records[sig] = (shared[0], args[:2] + shared[1][2:])

def for_skyrim(node):
    """Resolve a choice made for Oblivion or Fallout 3 to the value for other games."""
    if isinstance(node, list):
        return [for_skyrim(n) for n in node]
    if not isinstance(node, tuple):
        return node
    if node[0] == "call" and node[1] == ("id", "IfThen") and "IsOblivion" in str(node[2][0]):
        return for_skyrim(node[2][2])
    return tuple(for_skyrim(n) for n in node)

for name in ("wbDefinitionsCommon.pas", "wbDefinitionsTES5.pas"):
    text = open(f"{folder}/{name}", encoding="utf-8-sig", errors="replace").read()
    for found in re.finditer(r"(?m)^function (?:TwbGameDef\w*\.)?(wbIdleAnimation|wbHeadPart|wbCellGrid|wbOwnership|wbFaction|wbXLOD|wbActionFlag|wbRagdoll|wbRegionAreas|wbRegionSounds)\b[^\r\n]*\s+(?:var[^\n]*\n\s*)*?begin\b.*?\bResult :=", text, re.S):
        key = found.group(1).lower()
        expression = Parser(tokens(text[found.end():found.end() + 4000]), 0).expr()
        variables.setdefault(key, []).append(for_skyrim(expression))

# A node is ("sub", signature, title, data) or ("group", name, repeats, [nodes]).
# A value is (name, width, kind) with kind None when the bytes are not decoded.

def ident(node):
    while node[0] in ("call", "dot"):
        node = node[1]
    return node[1] if node[0] == "id" else None

def strip(node):
    """Remove method chains such as .SetRequired or .IncludeFlag(...)."""
    while True:
        if node[0] == "call" and node[1][0] == "dot":
            node = node[1][1]
        elif node[0] == "dot":
            node = node[1]
        else:
            return node

def signature(node):
    if node[0] == "id" and re.fullmatch(r"[A-Z0-9_]{4}", node[1]):
        return node[1]

def string(node, default=""):
    node = strip(node)
    if node[0] == "str":
        return node[1]
    if node[0] == "call" and ident(node) in ("IsSSE", "wbSSE"):
        return string(node[2][0], default)
    return default

def names(node, flags):
    """A list of flag or enum names, when it is written out literally."""
    node = strip(node)
    if node[0] == "id" and node[1].lower() in variables:
        return names(variables[node[1].lower()][-1], flags)
    if node[0] == "call" and ident(node) == "wbFlags" and node[2]:
        sparse = strip(node[2][0])
        if sparse[0] == "call" and ident(sparse) == "wbSparseFlags":
            pairs = strip(sparse[2][0])[1]
            return [(1 << pairs[at][1], string(pairs[at + 1])) for at in range(0, len(pairs) - 1, 2)
                    if pairs[at][0] == "num" and pairs[at][1] < 32 and string(pairs[at + 1])]
    if node[0] != "call" or ident(node) not in ("wbFlags", "wbEnum") or not node[2]:
        return []
    items = strip(node[2][0])
    found = []
    if items[0] == "list":
        for position, item in enumerate(items[1]):
            text = string(item)
            if text:
                found.append((1 << position if ident(node) == "wbFlags" else position, text))
    elif items[0] == "call" and ident(items) == "wbFlagsList":
        pairs = strip(items[2][0])
        for at in range(0, len(pairs[1]) - 1, 2):
            if pairs[1][at][0] == "num":
                found.append((1 << pairs[1][at][1], string(pairs[1][at + 1])))
    return [(value, text) for value, text in found if text and value < 2**32]

WIDTHS = {"itu8": (1, "Unsigned8"), "its8": (1, None), "itu16": (2, "Unsigned16"), "its16": (2, "Signed16"),
          "itu24": (3, None), "itu32": (4, "Unsigned32"), "its32": (4, "Signed32"), "itu64": (8, None),
          "its64": (8, None), "itu6to30": (None, None), "itu0": (0, None)}
FORMS = ("wbFormID", "wbFormIDCk", "wbFormIDCK", "wbFormIDCkNoReach")
TEXTS = ("wbString", "wbStringKC", "wbStringForward", "wbStringMgefCode")
LOCAL = ("wbLString", "wbLStringKC")

def split(args):
    """Leading signature, then the name, then the rest."""
    sig = None
    if args and signature(args[0]):
        sig, args = signature(args[0]), args[1:]
    name = ""
    if args and (args[0][0] == "str" or (args[0][0] == "call" and ident(args[0]) == "IsSSE")):
        name, args = string(args[0]), args[1:]
    return sig, name, args

def unknown(sig, name):
    return [("sub", sig, name, ("unknown",))] if sig else []

def values(node, depth=0):
    """The fixed-size values inside a struct member: a list, ending at the first unknown."""
    node = strip(node)
    if depth > 8:
        return [None]
    if node == ("id", "wbVec3PosRot"):
        return position_and_rotation()
    if node[0] == "id":
        found = variables.get(node[1].lower())
        return values(found[-1], depth + 1) if found else [None]
    if node[0] != "call":
        return [None]
    call, args = ident(node), node[2]
    if call in ("wbStruct", "wbStructSK", "wbStructExSK"):
        # The sorted kinds list their sort keys between the signature and the name.
        if args and signature(args[0]):
            args = args[1:]
        args = args[{"wbStruct": 0, "wbStructSK": 1, "wbStructExSK": 2}[call]:]
        _, name, rest = split(args)
        out = []
        for member in (rest[0][1] if rest and rest[0][0] == "list" else []):
            out += values(member, depth + 1)
            if out and out[-1] is None:
                break
        return out or [None]
    _, name, rest = split(args)
    if call == "wbInteger" and rest:
        width, kind = WIDTHS.get((ident(rest[0]) or "").lower(), (None, None))
        if width is None:
            return [None]
        table = names(rest[1], True) if len(rest) > 1 else []
        flags = len(rest) > 1 and ident(rest[1]) == "wbFlags" or (len(rest) > 1 and "Flags" in (ident(rest[1]) or ""))
        if table and width in (1, 2, 4) and flags:
            return [(name, width, f"Flags{width * 8}", table)]
        if table and width == 4:
            return [(name, width, "Enum32", table)]
        return [(name, width, kind)]
    if call == "wbFloat":
        return [(name, 4, "Float32")]
    if call == "wbFloatAngle":
        return [(name, 4, "Angle")]
    if call == "wbVec3PosRot":
        return position_and_rotation()
    if call in FORMS:
        return [(name, 4, "FormId")]
    if call in ("wbUnused", "wbByteArray", "wbUnknown"):
        size = next((a[1] for a in rest if a[0] == "num"), None)
        return [(name, size, None)] if size else [None]
    if call in ("wbByteColors", "wbByteRGBA"):
        return [(name, 4, None)]
    if call == "wbFloatColors":
        return [(name, 12, None)]
    if call == "wbVec3Rot":
        return [(f"{name or 'Rotation'} {axis}", 4, "Angle") for axis in "XYZ"]
    if call in ("wbVec3", "wbVec3Pos"):
        return [(f"{name or 'Vector'} {axis}", 4, "Float32") for axis in "XYZ"]
    return [None]

def optional_from(node):
    """The member number given to .SetOptionalFrom: it and what follows may be absent."""
    while node[0] in ("call", "dot"):
        if node[0] == "dot":
            node = node[1]
        elif node[1][0] == "dot":
            if node[1][2] == "SetOptionalFrom" and node[2] and node[2][0][0] == "num":
                return node[2][0][1]
            node = node[1][1]
        else:
            return None

def shortest(node, data):
    """Accept the shorter, older forms of a struct that SSEEdit marks as optional."""
    count = optional_from(node)
    if count is None or data[0] != "struct":
        return data
    bare = strip(node)
    listed = next((a for a in reversed(bare[2]) if strip(a)[0] == "list"), None)
    length = 0
    for member in (strip(listed)[1][:count] if listed else []):
        parts = values(member)
        if None in parts:
            return data
        length += sum(part[1] for part in parts)
    return ("struct", "Prefix", length, data[3]) if 0 < length < data[2] else data

def two_bytes(data):
    """A 16-bit set of flags as two bytes, so that a one-byte record still reads."""
    (name, _, _, table), = data[3]
    low = [(bit, text) for bit, text in table if bit < 256]
    high = [(bit >> 8, text) for bit, text in table if bit >= 256]
    return ("struct", "Prefix", 1, [(name, 0, "Flags8", low), (f"{name} 2", 1, "Flags8", high)])

def position_and_rotation():
    return [(f"Position {axis}", 4, "Float32") for axis in "XYZ"] + [
        (f"Rotation {axis}", 4, "Angle") for axis in "XYZ"]

def struct_data(parts):
    fields, offset, complete, seen = [], 0, True, collections.Counter()
    for part in parts:
        if part is None:
            complete = False
            break
        name, width, kind = part[:3]
        if kind:
            name = name or "Value"
            seen[name] += 1
            if seen[name] > 1:
                name = f"{name} {seen[name]}"
            fields.append((name, offset, kind, part[3] if len(part) > 3 else []))
        offset += width
    if not fields:
        return ("unknown",)
    return ("struct", "Exact" if complete else "Prefix", offset, fields)

def members(node, depth=0):
    raw, node = node, strip(node)
    if depth > 12:
        return []
    if node[0] == "list":
        return [m for item in node[1] for m in members(item, depth + 1)]
    if node[0] == "id":
        key = node[1].lower()
        if key == "nil":
            return []
        if key == "wbmhdtcell":
            return [("sub", "MHDT", "Max Height Data", ("unknown",))]
        if key == "wbobjectbounds":
            fields = [(n, i * 2, "Signed16", []) for i, n in enumerate(["X1", "Y1", "Z1", "X2", "Y2", "Z2"])]
            return [("sub", "OBND", "Object bounds", ("struct", "Exact", 12, fields))]
        if key == "wbgenericmodel":
            return members(("call", node, []), depth)
        if key == "wbenchantment":
            return members(("call", node, []), depth)
        if key == "wbkeywords":
            return [("sub", "KSIZ", "Keyword count", ("unknown",)), ("sub", "KWDA", "Keywords", ("links",))]
        found = variables.get(key)
        if found:
            return members(found[-1], depth + 1)
        problems[f"unknown name {node[1]}"] += 1
        return []
    if node[0] != "call":
        return []
    call, args = ident(node), node[2]
    if call == "wbRUnion":
        # The alternatives are the last list; a name and the function that picks come first.
        lists = [a for a in args if strip(a)[0] == "list"]
        found = []
        for item in (strip(lists[-1])[1] if lists else []):
            inner = members(item, depth + 1)
            found += inner if len(inner) < 2 else [("group", "", False, inner)]
        return [("choice", "", False, found)] if len(found) > 1 else found
    if call in ("wbRStruct", "wbRStructSK", "wbRStructExSK"):
        skip = {"wbRStructSK": 1, "wbRStructExSK": 2}.get(call, 0)
        _, name, rest = split(args[skip:])
        inner = members(rest[0], depth + 1) if rest else []
        # A procedure tree is its branches one after another; how they nest is not kept.
        if name == "Procedure Tree" and inner:
            inner = [("group", "Branch", True, inner)]
        return [("group", name, False, inner)] if inner else []
    if call in ("wbRArray", "wbRArrayS"):
        _, name, rest = split(args)
        inner = members(rest[0], depth + 1) if rest else []
        if len(inner) == 1 and inner[0][0] == "group":
            return [("group", name or inner[0][1], True, inner[0][3])]
        return [("group", name, True, inner)] if inner else []
    if call in ("wbStruct", "wbStructSK", "wbStructExSK"):
        tail = args[{"wbStructSK": 2, "wbStructExSK": 3}.get(call, 1):]
        sig = signature(args[0])
        name = string(tail[0]) if tail else ""
        return [("sub", sig, name, shortest(raw, struct_data(values(node))))] if sig else []
    if call in ("wbArray", "wbArrayS"):
        sig, name, rest = split(args)
        element = values(rest[0]) if rest else [None]
        links = len(element) == 1 and element[0] and element[0][2] == "FormId"
        return [("sub", sig, name, ("links",) if links else ("unknown",))] if sig else []
    if call in TEXTS or call in LOCAL:
        sig, name, _ = split(args)
        data = ("text", name) if call in TEXTS else ("local", name)
        return [("sub", sig, name, data)] if sig else []
    if call in FORMS or call in ("wbInteger", "wbFloat", "wbFloatAngle", "wbByteColors", "wbByteRGBA",
                                 "wbFloatColors", "wbVec3", "wbVec3Pos", "wbVec3Rot"):
        sig, name, _ = split(args)
        return [("sub", sig, name, struct_data(values(node)))] if sig else []
    if call == "wbVec3PosRot":
        sig = signature(args[0]) if args else None
        return [("sub", sig, "Position/Rotation", struct_data(position_and_rotation()))] if sig else []
    if call in ("wbOwnership", "wbFaction", "wbCellGrid", "wbXLOD", "wbActionFlag", "wbRagdoll",
                "wbRegionAreas", "wbRegionSounds"):
        return members(("id", call), depth)
    if call == "wbLeveledListEntry":
        # Built by a function there; this is what it returns for Skyrim.
        fields = [("Level", 0, "Unsigned16", []), (string(args[0]) or "Reference", 4, "FormId", []),
                  ("Count", 8, "Unsigned16", [])]
        return [("sub", "LVLO", "Leveled List Entry", ("struct", "Exact", 12, fields))]
    if call in ("wbFromVersion", "wbBelowVersion"):
        return members(args[1], depth + 1)
    if call == "wbTexturedModel":
        name = string(args[0])
        sigs = [signature(a) for a in strip(args[1])[1]]
        inner = [("sub", sigs[0], name, ("text", name))]
        inner += [("sub", s, "Model information", ("unknown",)) for s in sigs[1:]]
        inner += members(args[2], depth + 1) if len(args) > 2 else []
        return [("group", name, False, inner)]
    if call == "wbEnchantment":
        out = [("sub", "EITM", "Object Effect", ("struct", "Exact", 4, [("Object Effect", 0, "FormId", [])]))]
        if args and ident(args[0]) == "True":
            out.append(("sub", "EAMT", "Enchantment Amount",
                        ("struct", "Exact", 2, [("Enchantment Amount", 0, "Unsigned16", [])])))
        return out
    if call == "wbGenericModel":
        return [("group", "Model", False, [("sub", "MODL", "Model", ("text", "Model")),
                 ("sub", "MODT", "Model information", ("unknown",)),
                 ("sub", "MODS", "Alternate textures", ("textures",))])]
    if call == "wbKeywords":
        return members(("id", "wbKeywords"), depth)
    if call in ("IsSSE", "wbSSE"):
        return members(args[0], depth + 1)
    # A choice for another game: the second value is for every other game.
    if call in ("IsTES4FO3", "IsFO3", "IsSF1", "IsFO76", "IsFO4", "IsFO4Plus", "IsTES3", "IsTES4"):
        return members(args[1], depth + 1) if len(args) > 1 else []
    if call == "IfThen" and len(args) > 2 and re.search(r"Is(Oblivion|Fallout)", str(args[0])):
        return members(args[2], depth + 1)
    if call == "IfThen":
        problems["IfThen"] += 1
        return members(args[1], depth + 1)
    sig, name, _ = split(args)
    if not sig:
        problems[f"unconverted call {call}"] += 1
    return unknown(sig, name)

def flatten(nodes):
    for node in nodes:
        if node[0] == "sub":
            yield node
        else:
            yield from flatten(node[3])

def settle(nodes, conflicting):
    """A signature that means different things in one record gets no name and no layout."""
    return [("sub", n[1], "", ("unknown",)) if n[0] == "sub" and n[1] in conflicting
            else (n[0], n[1], n[2], settle(n[3], conflicting)) if n[0] != "sub" else n
            for n in nodes]

def rust(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'

tables = {}
def table(entries):
    key = tuple(entries)
    tables.setdefault(key, f"N{len(tables)}")
    return tables[key]

def data(d):
    if d[0] == "struct":
        fields = []
        for name, offset, kind, entries in d[3]:
            kind = f"Kind::{kind}({table(entries)})" if entries else f"Kind::{kind}"
            fields.append(f"f({rust(name)}, {offset}, {kind})")
        return f"Data::Struct {{ size: Size::{d[1]}({d[2]}), fields: const {{ &[{', '.join(fields)}] }} }}"
    if d[0] == "text":
        return f"text({rust(d[1] or 'Text')})"
    if d[0] == "local":
        return f"Data::LocalString {{ label: {rust(d[1] or 'Text')}, rules: *b\"CNAM\" }}"
    return {"links": "Data::Links", "textures": "Data::AlternateTextures", "unknown": "Data::Unknown"}[d[0]]

def emit(nodes, indent):
    pad = "    " * indent
    out = []
    for node in nodes:
        if node[0] == "sub":
            title = f"Some({rust(node[2])})" if node[2] else "None"
            out.append(f"{pad}s(b\"{node[1]}\", {title}, {data(node[3])}),\n")
        elif node[0] == "choice":
            out.append(f"{pad}c(const {{ &[\n{emit(node[3], indent + 1)}{pad}] }}),\n")
        else:
            out.append(f"{pad}g({rust(node[1])}, {str(node[2]).lower()}, const {{ &[\n{emit(node[3], indent + 1)}{pad}] }}),\n")
    return "".join(out)

body, total = "", 0
for sig, (how, args) in records.items():
    name = string(args[1]) if len(args) > 1 else ""
    lists = [a for a in args[2:] if strip(a)[0] == "list"]
    nodes = members(lists[-1]) if lists else []
    meanings = collections.defaultdict(set)
    for _, s, title, d in flatten(nodes):
        meanings[s].add((title, repr(d)))
    nodes = settle(nodes, {s for s, found in meanings.items() if len(found) > 1})
    if sig == "CELL":
        nodes = [(n[0], n[1], n[2], two_bytes(n[3])) if n[0] == "sub" and n[1] == "DATA" else n
                 for n in nodes]
    total += len(meanings)
    body += f"    r(b\"{sig}\", {rust(name or sig)}, const {{ &[\n{emit(nodes, 2)}    ] }}),\n"

header = f"""// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Generated by `tools/port.py`; do not edit. Converted from `wbDefinitionsCommon.pas`
//! and `wbDefinitionsTES5.pas` of SSEEdit (xEdit, https://github.com/TES5Edit/TES5Edit),
//! commit {commit}.
//!
//! For showing records only. Nothing here allows an edit or says where links are.

use crate::{{Data, Edit, Field, Group, Kind, Member, Names, Record, Size, Subrecord, Text}};

pub(crate) const fn f(name: &'static str, offset: usize, kind: Kind) -> Field {{
    Field {{ name, offset, kind, edit: Edit::Locked }}
}}

pub(crate) const fn s(signature: &[u8; 4], title: Option<&'static str>, data: Data) -> Member {{
    Member::One(Subrecord {{ signature: *signature, title, data, target: None }})
}}

pub(crate) const fn g(name: &'static str, repeats: bool, members: &'static [Member]) -> Member {{
    Member::Group(Group {{ name, repeats, members }})
}}

pub(crate) const fn c(alternatives: &'static [Member]) -> Member {{
    Member::Choice(alternatives)
}}

pub(crate) const fn r(signature: &[u8; 4], name: &'static str, members: &'static [Member]) -> Record {{
    Record {{ signature: *signature, name, complete: false, members }}
}}

pub(crate) const fn text(label: &'static str) -> Data {{
    Data::Text(Text {{ label, editable: false, multiline: false, file: None }})
}}

"""
constants = "".join(
    f"const {name}: Names = &[{', '.join(f'({v}, {rust(t)})' for v, t in key)}];\n"
    for key, name in tables.items())
open(output, "w").write(header + constants + "\n#[rustfmt::skip]\npub const RECORDS: &[Record] = &[\n" + body + "];\n")
print(len(records), "records,", total, "subrecords")
for text, count in problems.most_common():
    print(count, text)

# Conditions: the function list and the names of the values that functions take.
import os

def version_text(node):
    """The Skyrim text of a name that differs between games."""
    node = strip(node)
    if node[0] == "call" and ident(node) in ("IsTES5", "IsSSE", "wbSSE"):
        return version_text(node[2][0])
    if node[0] == "call" and ident(node) in ("IsSF1", "IsFO4Plus", "IsFO4", "IsTES4", "IsTES3", "IsFO3"):
        return version_text(node[2][1]) if len(node[2]) > 1 else ""
    return string(node)

def number(node):
    node = strip(node)
    if node[0] == "num":
        return int(node[1])
    if node[0] == "call" and ident(node) == "Int64":
        return number(node[2][0])
    if node[0] == "op" and node[1] == "-":
        return -number(node[2])

def enum_entries(call):
    args, found = call[2], {}
    for position, item in enumerate(strip(args[0])[1] if args else []):
        found[position] = version_text(item)
    if len(args) > 1 and strip(args[1])[0] == "list":
        pairs = strip(args[1])[1]
        for at in range(0, len(pairs) - 1, 2):
            found[number(pairs[at])] = version_text(pairs[at + 1])
    return [(value & 0xFFFFFFFF, text) for value, text in found.items() if value is not None and text]

def enum(toks, name):
    """The `wbEnum(...)` that a variable or a function called `name` gives."""
    for i, (kind, value) in enumerate(toks):
        if value != name:
            continue
        following = [v for _, v in toks[i + 1:i + 12]]
        if not following or following[0] not in (":=", ":"):
            continue
        for at, word in enumerate(following):
            if word == "wbEnum":
                return enum_entries(Parser(toks, i + 1 + at).expr())
    raise SystemExit(f"no list of names for {name}")

both = "".join(open(f"{folder}/{n}", encoding="utf-8-sig", errors="replace").read()
               for n in ("wbDefinitionsCommon.pas", "wbDefinitionsTES5.pas"))
both_tokens = tokens(both)
ENUMS = {"ptActorValue": "gdActorValueEnum", "ptAlignment": "wbAlignmentEnum", "ptAxis": "wbAxisEnum",
         "ptCastingSource": "wbCastingSourceEnum", "ptCrimeType": "wbCrimeTypeEnum",
         "ptCriticalStage": "wbCriticalStageEnum", "ptFormType": "wbFormTypeEnum",
         "ptFurnitureAnim": "wbFurnitureAnimEnum", "ptFurnitureEntry": "wbFurnitureEntryEnum",
         "ptMiscStat": "wbMiscStatEnum", "ptPlayerAction": "wbPlayerActionEnum", "ptSex": "wbSexEnum",
         "ptWardState": "wbWardStateEnum"}
NUMBERS = ("ptInteger", "ptQuestStage", "ptAlias", "ptPackdata", "ptEvent", "ptVATSValueFunction",
           "ptVATSValueParam")

def parameter(kind):
    if kind in (None, "", "ptNone"):
        return "P::None"
    if kind in ENUMS:
        return f"P::Names({kind[2:].upper()})"
    if kind == "ptFloat":
        return "P::Float"
    if kind == "ptString":
        return "P::Text"
    if kind in NUMBERS:
        return "P::Number"
    # References can be an alias or package data instead, depending on the condition's flags.
    return "P::Reference" if kind in ("ptReference", "ptActor", "ptPackage") else "P::Link"

functions = re.findall(
    r"\(Index:\s*(\d+); Name: '([^']+)'(?:; ParamType1: (pt\w+))?(?:; ParamType2: (pt\w+))?", both)
text = header.split("use crate")[0].replace("Converted from", "Condition functions converted from")
text += "use crate::{Names, conditions::Parameter as P};\n\n"
for kind, name in ENUMS.items():
    entries = ", ".join(f"({v}, {rust(t)})" for v, t in enum(both_tokens, name))
    text += f"const {kind[2:].upper()}: Names = &[{entries}];\n"
text += "\n/// Function number, name and what its two parameters are, in number order.\n#[rustfmt::skip]\n"
text += "pub(crate) const FUNCTIONS: &[(u16, &str, P, P)] = &[\n"
for index, name, first, second in sorted(functions, key=lambda f: int(f[0])):
    text += f"    ({index}, {rust(name)}, {parameter(first)}, {parameter(second)}),\n"
text += "];\n"
open(os.path.join(os.path.dirname(os.path.abspath(output)), "condition_table.rs"), "w").write(text)
print(len(functions), "condition functions")
