"""List what the tests cover, and compare it with docs/FEATURE_MAP.md.

    python scripts/test_scenarios.py           write docs/TEST_SCENARIOS.md
    python scripts/test_scenarios.py --check   write nothing; fail when it is out of date

Both also check docs/FEATURE_MAP.md: they fail when it names a test that does not exist,
and list the features that no test covers. The same code always gives the same text. Only
Python's own library is needed.
"""
import argparse
import re
import sys
from pathlib import Path

STORIES = "crates/sesp-desktop/src/views/tests/e2e.rs"
OUTPUT = "docs/TEST_SCENARIOS.md"
FEATURES = "docs/FEATURE_MAP.md"
LONGEST = 200

WORDS = {
    "ai": "AI", "bsa": "BSA", "crc32": "CRC-32", "english": "English", "esl": "ESL",
    "fov": "FOV", "hedr": "HEDR", "id": "ID", "ids": "IDs", "ipc": "IPC", "korean": "Korean",
    "mcp": "MCP", "mo2": "MO2", "npc": "NPC", "npcs": "NPCs", "sseedit": "SSEEdit",
    "tes4": "TES4", "utf8": "UTF-8", "windows": "windows",
}


# ---------------------------------------------------------------- reading Rust

def mask(source):
    """The same text with comments and the insides of strings blanked, so that brackets
    and words can be looked for without being misled. Keeps every position."""
    out = list(source)
    at = 0

    def blank(start, end):
        for i in range(start, min(end, len(out))):
            if out[i] != "\n":
                out[i] = " "

    while at < len(source):
        if source.startswith("//", at):
            end = source.find("\n", at)
            end = len(source) if end < 0 else end
            blank(at, end)
            at = end
        elif source.startswith("/*", at):
            depth, end = 1, at + 2
            while end < len(source) and depth:
                if source.startswith("/*", end):
                    depth, end = depth + 1, end + 2
                elif source.startswith("*/", end):
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
            blank(at, end)
            at = end
        elif raw := re.compile(r'b?r(#*)"').match(source, at):
            if at and (source[at - 1].isalnum() or source[at - 1] == "_"):
                at += 1
                continue
            end = source.find('"' + raw.group(1), raw.end())
            end = len(source) if end < 0 else end
            blank(raw.end(), end)
            at = end + 1 + len(raw.group(1))
        elif source[at] == '"':
            end = at + 1
            while end < len(source) and source[end] != '"':
                end += 2 if source[end] == "\\" else 1
            blank(at + 1, end)
            at = end + 1
        elif char := re.compile(r"'(\\u\{[^}]*\}|\\x..|\\.|[^\\'\n])'").match(source, at):
            blank(at + 1, char.end() - 1)
            at = char.end()
        else:
            at += 1
    return "".join(out)


def closing(masked, start):
    """The position of the bracket that closes the one at `start`."""
    depth = 0
    for at in range(start, len(masked)):
        if masked[at] in "([{":
            depth += 1
        elif masked[at] in ")]}":
            depth -= 1
            if depth == 0:
                return at
    raise ValueError("a bracket is not closed")


def split(source, separator=","):
    """Split at the separators that stand outside brackets and strings."""
    masked = mask(source)
    parts, depth, start, at = [], 0, 0, 0
    while at < len(masked):
        if masked[at] in "([{":
            depth += 1
        elif masked[at] in ")]}":
            depth -= 1
        elif depth == 0 and masked.startswith(separator, at):
            parts.append(source[start:at])
            at += len(separator)
            start = at
            continue
        at += 1
    parts.append(source[start:])
    return [part.strip() for part in parts if part.strip()]


TEST = re.compile(r"#\[\s*(?:\w+::)*test\b[^\]]*\]((?:\s*#\[[^\]]*\])*)\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)")


ATTRIBUTES = re.compile(r"(?:#\[[^\]]*\]\s*)+$")


def system_of(attributes):
    """On which systems a test is compiled, when it is not all of them."""
    condition = re.search(r"#\[\s*cfg\((.*?)\)\s*\]", attributes, re.S)
    if not condition:
        return None
    condition = re.sub(r"\s+", " ", condition.group(1)).strip()
    if condition == "windows":
        return "only on Windows"
    if condition in ("unix", "not(windows)", 'target_os = "linux"', 'target_os = "macos"'):
        return "never runs on Windows"
    return f"only with `{condition}`"


def tests_in(source):
    """Every test function: its name, body and how it is run."""
    masked = mask(source)
    random = []
    for found in re.finditer(r"\bproptest!\s*\{", masked):
        random.append((found.start(), closing(masked, found.end() - 1)))
    for found in TEST.finditer(masked):
        arguments = masked.index("(", found.end())
        start = masked.index("{", closing(masked, arguments))
        end = closing(masked, start)
        before = ATTRIBUTES.search(masked, max(0, found.start() - 500), found.start())
        attributes = source[before.start() if before else found.start():found.end()]
        yield {
            "name": found.group(2),
            "body": source[start + 1:end],
            "ignored": "ignore" in found.group(1),
            "system": system_of(attributes),
            "random": any(a < found.start() < b for a, b in random),
        }


# ---------------------------------------------------------------- the steps of a story

def quoted(code):
    """Code on one line, as Markdown."""
    code = re.sub(r"\s+", " ", code).strip().rstrip(",")
    if text := re.fullmatch(r'&?(?:format!\()?b?"((?:[^"\\]|\\.)*)"\)?', code):
        code = re.sub(r'\\(["\\])', r"\1", text.group(1))
    if len(code) > LONGEST:
        code = code[: LONGEST - 1] + "…"
    return f"`` {code} ``" if "`" in code else f"`{code}`"


ACTIONS = {
    "click": "Click {}",
    "double_click": "Double-click {}",
    "right_click": "Right-click {}",
    "type_text": "Type {}",
    "keys": "Press {}",
    "edit": "Change {} to {}",
    "fill": "Fill {} with {}",
    "drag": "Drag {} by {}",
    "open_record": "Open the record {2} ({1}) of {0}",
    "save_everything": "Save everything",
    "place": "Find {} on the screen",
}
SIMULATED = {
    "close": "Close the window",
    "click": "Click there",
    "new_path_selection": "Pick a place in the system's file window",
    "resize": "Resize the window",
}
STARTS = {
    "App::with_dress(": "Start with `Outfit.esp` loaded and its armor `Dress` open",
    "App::start(": "Start at the list of plugins",
}
STEP = re.compile(
    r"(?P<closure>\blet\s+(?P<name>\w+)\s*=\s*\|(?P<params>[^|]*)\|\s*\{)"
    r"|(?P<loop>\bfor\s+(?P<item>[^{;]+?)\s+in\s+(?P<list>[^{;]*(?:\[[^\]]*\])?[^{;]*?)\s*\{)"
    r"|(?P<check>\b(?:prop_)?assert(?P<kind>_eq|_ne)?!\s*\()"
    r"|(?P<simulate>\bapp\s*\.\s*cx\s*\.\s*simulate_(?P<what>\w+)\s*\()"
    r"|(?P<action>\bapp\s*\.\s*(?P<method>" + "|".join(ACTIONS) + r")\s*\()"
    r"|(?P<ask>\bask\s*\()"
    r"|(?P<call>\b(?P<called>\w+)\s*\(\s*&mut\s+app\b)"
)


def check_text(kind, source):
    """What an assertion says, in words where its form is known."""
    parts = split(source)
    if kind is None:
        said = []
        for part in split(parts[0], "&&"):
            seen = re.fullmatch(r"(!?)\s*app\.sees\((.*)\)", part, re.S)
            if seen:
                said.append(f"{quoted(seen.group(2))} is {'not ' if seen.group(1) else ''}on the screen")
            else:
                said.append(quoted(part))
        return "; ".join(said)
    left, right = parts[0], parts[1]
    verb = "is not" if kind == "_ne" else "is"
    if re.fullmatch(r"app\s*\.changes\(\)", left):
        return f"the number of unsaved changes {verb} {quoted(right)}"
    if re.fullmatch(r"app\s*\.shown\(\)", left):
        return f"the open record {verb} {quoted(right)}"
    if re.fullmatch(r"app\s*\.marked\(\)", left):
        return f"the fields marked as changed: {quoted(right)}"
    if found := re.fullmatch(r"app\s*\.file\((.*)\)", left, re.S):
        if right == "original":
            return f"the file {quoted(found.group(1))} {verb} as it was at the start"
        return f"the file {quoted(found.group(1))} {verb} {quoted(right)}"
    if found := re.fullmatch(r"app\s*\.values\((.*)\)", left, re.S):
        return f"the rows {quoted(found.group(1))} show {quoted(right)}"
    if found := re.fullmatch(r"app\s*\.saved\((.*)\)", left, re.S):
        plugin, record, field = split(found.group(1))
        return f"in the file {quoted(plugin)}, {quoted(field)} of {quoted(record)} {verb} {quoted(right)}"
    return f"{quoted(left)} {verb} {quoted(right)}"


def steps_of(body, closures=None, depth=0):
    """The steps, checks and remarks of a story, in the order they are written."""
    closures = dict(closures or {})
    masked = mask(body)
    found = [(m.start(), "step", m) for m in STEP.finditer(masked)]
    remark = re.compile(r"^[ \t]*//(?!/)[ \t]?(.*(?:\n[ \t]*//(?!/).*)*)", re.M)
    for m in remark.finditer(body):
        start = body.index("//", m.start())
        if masked[start:start + 2] == "  ":
            found.append((start, "remark", m))
    steps, until = [], 0
    for start, sort, m in sorted(found, key=lambda it: it[0]):
        if start < until:
            continue
        if sort == "remark":
            text = " ".join(re.sub(r"^[ \t]*//[ \t]?", "", line).strip() for line in m.group(1).split("\n"))
            steps.append((depth, "remark", text))
            continue
        end = closing(masked, m.end() - 1) if masked[m.end() - 1] in "({" else None
        inside = body[m.end():end] if end else ""
        if m["closure"]:
            params = [part.split(":")[0].strip() for part in split(m["params"])]
            closures[m["name"]] = (params, inside)
            until = end
        elif m["loop"]:
            steps.append((depth, "step", f"For each {quoted(m['item'])} in {quoted(body[m.start('list'):m.end('list')])}:"))
            steps += steps_of(inside, closures, depth + 1)
            until = end
        elif m["check"]:
            steps.append((depth, "check", check_text(m["kind"], inside)))
            until = end
        elif m["simulate"]:
            what = m["what"]
            steps.append((depth, "step", SIMULATED.get(what, what.replace("_", " ").capitalize())))
        elif m["ask"]:
            steps.append((depth, "step", "An AI app asks the app"))
        elif m["action"]:
            values = [quoted(part) for part in split(inside)]
            steps.append((depth, "step", ACTIONS[m["method"]].format(*values)))
            until = end
        elif m["called"] in closures:
            params, inner = closures.pop(m["called"])
            closures[m["called"]] = (params, inner)
            opening = masked.index("(", m.start())
            given = split(body[opening + 1:closing(masked, opening)])
            for name, value in zip(params, given):
                if name != "app":
                    inner = re.sub(rf"\b{re.escape(name)}\b", lambda _: value, inner)
            others = {key: value for key, value in closures.items() if key != m["called"]}
            steps += steps_of(inner, others, depth)
            until = closing(masked, opening)
    return steps


# ---------------------------------------------------------------- writing

def sentence(name):
    words = [WORDS.get(word, word) for word in name.split("_")]
    words[0] = words[0][:1].upper() + words[0][1:]
    return " ".join(words)


def with_constants(source):
    """The same code with the names of text constants replaced by their text."""
    for name, text in re.findall(r'^const (\w+): &str = ("[^"]*");', source, re.M):
        source = re.sub(rf"(?<!const )\b{name}\b", lambda _: text, source)
    return source


def collect(root):
    """The tests of every file, by path."""
    files = {}
    for path in sorted(root.glob("crates/*/**/*.rs"), key=lambda it: it.as_posix()):
        name = path.relative_to(root).as_posix()
        if "/target/" in name:
            continue
        found = list(tests_in(with_constants(path.read_text(encoding="utf-8"))))
        if found:
            files[name] = found
    return files


def document(files):
    total = sum(len(tests) for tests in files.values())
    stories = files.get(STORIES, [])
    out = [
        "# What the tests cover",
        "",
        "Made by `python scripts/test_scenarios.py` from the test code. Do not edit it; run the script again.",
        "",
        "It shows what is tested, not what is missing: [FEATURE_MAP.md](FEATURE_MAP.md) says what should",
        "work. A name is what its author promised. Only the checks show what is looked at.",
        "",
        f"{total} tests, of which {len(stories)} are user stories.",
        "",
        "## User stories",
        "",
        "Each one starts the app in a simulated window and uses only the mouse and the keyboard. Names such as",
        "`save-all` are the names of buttons in the code. Open a story to see its steps.",
        "",
    ]
    for test in stories:
        out += ["<details>", f"<summary>{sentence(test['name'])}</summary>", "", f"`{test['name']}`", ""]
        start = next((text for call, text in STARTS.items() if call in test["body"]), None)
        out += [f"- {start}"] if start else []
        for depth, sort, text in steps_of(test["body"]):
            text = {"check": f"**Check:** {text}", "remark": f"*{text}*" if "*" not in text else text}.get(sort, text)
            out.append("  " * depth + "- " + text)
        out += ["", "</details>", ""]
    out += ["## Other tests", "", "By crate and file. The name in the code is the sentence with `_` between the words.", ""]
    crate = None
    for name, tests in files.items():
        if name == STORIES:
            continue
        if name.split("/")[1] != crate:
            crate = name.split("/")[1]
            count = sum(len(them) for path, them in files.items() if path.split("/")[1] == crate and path != STORIES)
            out += [f"### {crate} ({count})", ""]
        out += [f"[`{name.split('/', 2)[2]}`](../{name})", ""]
        for test in tests:
            marks = [text for key, text in [("random", "random input"), ("ignored", "runs only on request")] if test[key]]
            marks += [test["system"]] if test["system"] else []
            out.append(f"- {sentence(test['name'])}" + (f" *({', '.join(marks)})*" if marks else ""))
        out.append("")
    return "\n".join(out).rstrip() + "\n"


# ---------------------------------------------------------------- the feature map

def features_in(text):
    """The rows of every table that has a Test column: line, feature, tests, and whether
    it says that there is none."""
    columns = None
    for number, line in enumerate(text.splitlines(), 1):
        if not line.lstrip().startswith("|"):
            columns = None
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if columns is None:
            columns = [cell.lower() for cell in cells]
        elif "test" in columns and not all(re.fullmatch(r":?-+:?", cell) for cell in cells):
            cell = cells[columns.index("test")] if len(cells) == len(columns) else ""
            yield number, cells[0], re.findall(r"`(\w+)`", cell), cell.lower().startswith("none")


def compare(text, names):
    """What is wrong with the feature map, the features without a test, and how many."""
    wrong, gaps, count = [], [], 0
    for line, feature, tests, none in features_in(text):
        count += 1
        for test in tests:
            if test not in names:
                wrong.append(f"{FEATURES}:{line}: \"{feature}\" names the test {test}, which does not exist")
        if none and tests:
            wrong.append(f"{FEATURES}:{line}: \"{feature}\" says none and also names a test")
        elif none:
            gaps.append(feature)
        elif not tests:
            wrong.append(f"{FEATURES}:{line}: \"{feature}\" needs a test name in backticks, or none")
    return wrong, gaps, count


def run(root, check):
    files = collect(root)
    names = [test["name"] for tests in files.values() for test in tests]
    wrong = [f"two tests are named {name}" for name in sorted({it for it in names if names.count(it) > 1})]
    text = document(files)
    output = root / OUTPUT
    if check:
        if not output.exists() or output.read_text(encoding="utf-8") != text:
            wrong.append(f"{OUTPUT} is out of date: run python scripts/test_scenarios.py")
    else:
        output.write_text(text, encoding="utf-8", newline="\n")
    print(f"{len(names)} tests in {len(files)} files")
    for tests in files.values():
        for test in tests:
            if test["system"] == "never runs on Windows":
                print(f"  never runs on Windows: {test['name']}")
    features = root / FEATURES
    if features.exists():
        errors, gaps, count = compare(features.read_text(encoding="utf-8"), set(names))
        wrong += errors
        print(f"{count} features, {len(gaps)} without a test")
        for gap in gaps:
            print(f"  no test: {gap}")
    for problem in wrong:
        print(f"ERROR {problem}")
    return 1 if wrong else 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="write nothing; fail when the list is out of date")
    sys.exit(run(Path(__file__).resolve().parent.parent, parser.parse_args().check))
