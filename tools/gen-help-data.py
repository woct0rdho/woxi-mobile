#!/usr/bin/env python3
"""Generate `engine/data/help.json` from the pinned Woxi documentation.

The documentation pages under `tests/cli/**` of the Woxi repository are the
hand-written reference pages (with executable `scrut` examples). This script:
- Reads the pages at the pinned Woxi tag/commit (checks out a sparse clone at
  that commit if no local checkout is given).
- Parses explicit `` ### `Fn[...]` `` form headings (validated as symbolic forms) and
  derives additional forms from validated doc examples by parsing each example
  with Woxi's own parser and classifying its arguments to the page's function.
- Validates documented examples by evaluating them with the pinned Woxi
  interpreter (through `engine/examples/docs_probe.rs`) and keeps only examples
  whose output matches the documentation.
- Writes the compact generated artifact used by the engine's help cards. The
  array forms are also validated as concrete calls: every kept help example
  evaluates successfully.

The app never downloads or parses docs at runtime. Regenerate after bumping Woxi
and update `WOXI_TAG`/`WOXI_COMMIT` together with `engine/Cargo.toml`.

Usage:
    python tools/gen-help-data.py [--docs <path/to/Woxi/checkout>] [--out path]

Without `--docs` the script fetches a sparse checkout of `tests/cli` at the
pinned commit into the system temp directory.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
import tempfile
from collections import OrderedDict, defaultdict
from pathlib import Path

WOXI_REPO = "https://github.com/ad-si/Woxi"
WOXI_TAG = "v0.5.0"
WOXI_COMMIT = "1d2a8d38ec8d4502311965dac481df7025354a72"
WOXI_LICENSE = "AGPL-3.0-or-later"

REPO_ROOT = Path(__file__).resolve().parent.parent
ENGINE_DIR = REPO_ROOT / "engine"
DEFAULT_OUT = ENGINE_DIR / "data" / "help.json"

MAX_FORMS_PER_FUNCTION = 12
MAX_SLOT_EXAMPLES = 3
MAX_EXAMPLES_PER_FUNCTION = 6

BOUND_WORDS = {
    "max",
    "min",
    "step",
    "imax",
    "imin",
    "xmin",
    "xmax",
    "tmin",
    "tmax",
    "umin",
    "umax",
    "vmin",
    "vmax",
    "ymin",
    "ymax",
    "zmin",
    "zmax",
    "n",
    "m",
    "k",
    "x0",
    "y0",
    "z0",
    "t0",
    "inf",
    "infinity",
}

KNOWN_CONSTANTS = {
    "Pi",
    "E",
    "I",
    "Infinity",
    "ComplexInfinity",
    "Indeterminate",
    "Degree",
    "GoldenRatio",
    "EulerGamma",
    "Catalan",
    "Glaisher",
    "Khinchin",
    "True",
    "False",
    "Null",
}


def ensure_docs(docs_arg: str | None) -> Path:
    if docs_arg:
        root = Path(docs_arg).resolve()
    else:
        root = Path(tempfile.gettempdir()) / f"woxi-docs-{WOXI_TAG}"
        if not (root / "tests" / "cli").is_dir():
            if root.exists():
                subprocess.run(["git", "-C", str(root), "fetch", "--depth", "1", "origin", WOXI_TAG], check=False)
            else:
                subprocess.run(
                    [
                        "git",
                        "clone",
                        "--depth",
                        "1",
                        "--branch",
                        WOXI_TAG,
                        "--filter=blob:none",
                        "--sparse",
                        WOXI_REPO,
                        str(root),
                    ],
                    check=True,
                )
            subprocess.run(["git", "-C", str(root), "sparse-checkout", "set", "tests/cli"], check=True)
    ci = root / "tests" / "cli"
    if not ci.is_dir():
        raise SystemExit(f"docs directory not found: {ci}")
    git_dir = root / ".git"
    if git_dir.exists():
        head = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True, check=True
        ).stdout.strip()
        if head != WOXI_COMMIT:
            raise SystemExit(
                f"docs checkout is at {head}, expected pinned commit {WOXI_COMMIT} ({WOXI_TAG}). "
                "Fetch or checkout the pinned tag, or pass a matching --docs path"
            )
    return ci


def parse_blocks(text: str):
    """Yield (argv, expected_output) for each shell command in ```scrut fences."""
    pattern = re.compile(r"(?ms)^```scrut[ \t]*\r?\n(.*?)^```[ \t]*\r?$")
    for m in pattern.finditer(text):
        lines = m.group(1).splitlines()
        i = 0
        while i < len(lines):
            line = lines[i]
            if line.startswith("$ "):
                cmdline = line[2:]
                try:
                    argv = shlex.split(cmdline, posix=True)
                except ValueError:
                    argv = cmdline.split()
                j = i + 1
                expected = []
                while j < len(lines) and not lines[j].startswith("$ "):
                    expected.append(lines[j])
                    j += 1
                yield argv, "\n".join(expected)
                i = j
            else:
                i += 1


def split_top_level(text: str) -> list[str]:
    """Split a prototype argument list on top-level commas."""
    parts = []
    depth = 0
    current = []
    in_string = False
    i = 0
    while i < len(text):
        ch = text[i]
        if in_string:
            current.append(ch)
            if ch == "\\" and i + 1 < len(text):
                current.append(text[i + 1])
                i += 2
                continue
            if ch == '"':
                in_string = False
            i += 1
            continue
        if ch == '"':
            in_string = True
            current.append(ch)
        elif ch in "{[(<":
            if ch == "<" and i + 1 < len(text) and text[i + 1] == "|":
                depth += 1
                current.append("|")
                i += 2
                continue
            depth += 1
            current.append(ch)
        elif ch in "}])" or ch == ">" and i > 0 and text[i - 1] == "|":
            depth -= 1
            current.append(ch)
        elif ch == "," and depth == 0:
            parts.append("".join(current).strip())
            current = []
        else:
            current.append(ch)
        i += 1
    if current or parts:
        tail = "".join(current).strip()
        if tail or not parts:
            parts.append(tail)
    return [p for p in parts if p != ""] if parts else []


def normalize_markdown_text(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def parse_scrut_block(content: str):
    """Turn a scrut block into documentation example/code blocks in order."""
    lines = content.splitlines()
    blocks = []
    i = 0
    while i < len(lines):
        line = lines[i]
        if not line.startswith("$ "):
            raw = []
            while i < len(lines) and not lines[i].startswith("$ "):
                raw.append(lines[i])
                i += 1
            value = "\n".join(raw).strip("\n")
            if value.strip():
                blocks.append({"kind": "code", "text": value})
            continue
        command = line[2:].strip()
        output_lines = []
        i += 1
        while i < len(lines) and not lines[i].startswith("$ "):
            output_lines.append(lines[i])
            i += 1
        try:
            argv = shlex.split(command, posix=True)
        except ValueError:
            argv = command.split()
        output = "\n".join(output_lines).strip("\n").replace("\x00", "Null")
        code = None
        if argv and argv[0] == "wo" and len(argv) >= 2:
            code = argv[1]
        elif argv and argv[0] == "woxi" and len(argv) >= 3 and argv[1] == "eval":
            code = argv[2]
        if code is not None:
            block = {"kind": "example", "code": code}
            if output:
                block["output"] = output
            blocks.append(block)
        else:
            raw = ["$ " + command] + output_lines
            blocks.append({"kind": "code", "text": "\n".join(raw).rstrip("\n")})
    return blocks


def parse_doc_page(text: str):
    """Extract the manual documentation body of a function page as blocks.

    Headings keep their level, paragraphs/list items keep inline markdown (rendered
    by the card), and scrut blocks become non-clickable example blocks with their
    documented output. The page title is shown by the card itself.
    """
    text = re.sub(r"<!--.*?-->", "", text, flags=re.DOTALL)
    lines = text.splitlines()
    blocks = []
    paragraph = []
    list_items = None

    def flush_paragraph():
        nonlocal paragraph
        if paragraph:
            value = normalize_markdown_text(" ".join(paragraph))
            if value:
                blocks.append({"kind": "paragraph", "text": value})
            paragraph = []

    def flush_list():
        nonlocal list_items
        if list_items:
            items = [normalize_markdown_text(item) for item in list_items]
            items = [item for item in items if item]
            if items:
                blocks.append({"kind": "list", "items": items})
        list_items = None

    i = 0
    while i < len(lines):
        raw = lines[i].rstrip("\r")
        stripped = raw.strip()
        if stripped.startswith("```"):
            flush_paragraph()
            flush_list()
            lang = stripped[3:].strip()
            fence_lines = []
            i += 1
            while i < len(lines) and not lines[i].strip().startswith("```"):
                fence_lines.append(lines[i].rstrip("\r"))
                i += 1
            i += 1
            content = "\n".join(fence_lines).rstrip("\n")
            if not content.strip():
                continue
            if lang.startswith("scrut"):
                blocks.extend(parse_scrut_block(content))
            else:
                blocks.append({"kind": "code", "text": content})
            continue
        if not stripped:
            flush_paragraph()
            flush_list()
            i += 1
            continue
        heading = re.match(r"^(#{1,4})\s+(.*)$", stripped)
        if heading:
            flush_paragraph()
            flush_list()
            level = len(heading.group(1))
            title = normalize_markdown_text(heading.group(2))
            if level >= 2 and title:
                blocks.append({"kind": "heading", "level": level, "text": title})
            i += 1
            continue
        if stripped.startswith(("- ", "* ")):
            flush_paragraph()
            if list_items is None:
                list_items = []
            list_items.append(stripped[2:].strip())
            i += 1
            continue
        if list_items is not None and raw.startswith((" ", "\t")):
            list_items[-1] = list_items[-1] + " " + stripped
            i += 1
            continue
        flush_list()
        paragraph.append(stripped)
        i += 1
    flush_paragraph()
    flush_list()
    return blocks


def scan_docs(ci: Path):
    examples = []
    headings = []
    pages = OrderedDict()
    doc_sources = {}
    for dirpath, dirnames, names in os.walk(ci):
        dirnames.sort()
        for name in sorted(names):
            if not name.endswith(".md"):
                continue
            path = Path(dirpath) / name
            rel = path.relative_to(ci).as_posix()
            if rel.startswith("comparison/"):
                continue
            text = path.read_text(encoding="utf-8")
            m = re.match(r"^# `([A-Za-z][A-Za-z0-9]*)`", text)
            head = m.group(1) if m else None
            if head:
                pages.setdefault(head, []).append(rel)
                blocks = parse_doc_page(text)
                if blocks and (head not in doc_sources or len(text) > doc_sources[head][0]):
                    doc_sources[head] = (len(text), blocks)
            for argv, expected in parse_blocks(text):
                if len(argv) >= 2 and argv[0] == "wo":
                    code = argv[1]
                    examples.append(
                        {
                            "path": rel,
                            "head": head,
                            "code": code,
                            "expected": expected,
                        }
                    )
            if head:
                # Only the page's own `` ### `Name[...]` `` headings.
                for hm in re.finditer(r"(?m)^### `([A-Za-z][A-Za-z0-9]*)\[(.*)\]\`\s*$", text):
                    if hm.group(1) == head:
                        headings.append(
                            {
                                "path": rel,
                                "head": head,
                                "args": hm.group(2),
                            }
                        )
    docs = OrderedDict((head, doc_sources[head][1]) for head in sorted(doc_sources))
    return pages, examples, headings, docs


def run_probe(analyze, evaluate, heads=None):
    with tempfile.TemporaryDirectory(prefix="woxi-help-") as tmp:
        inp = Path(tmp) / "in.json"
        out = Path(tmp) / "out.json"
        request = {"analyze": analyze, "evaluate": evaluate}
        if heads is not None:
            request["heads"] = heads
        inp.write_text(json.dumps(request), encoding="utf-8")
        cmd = [
            "cargo",
            "run",
            "--quiet",
            "--profile",
            "fast",
            "--example",
            "docs_probe",
            "--",
            str(inp),
            str(out),
        ]
        result = subprocess.run(cmd, check=False, cwd=str(ENGINE_DIR), capture_output=True, text=True)
        if result.returncode != 0:
            sys.stderr.write(result.stderr)
            raise SystemExit(f"docs_probe failed ({result.returncode})")
        return json.loads(out.read_text(encoding="utf-8"))


def normalize_output(text: str) -> str:
    if text == "\x00":
        return "Null"
    return text


def output_matches(expected: str, output: str, ok: bool, error: str | None) -> bool:
    exp = expected.strip()
    if not ok:
        return exp == "Null" and error is not None and "Empty input" in error
    out = normalize_output(output).strip()
    if exp.endswith(" (regex)"):
        try:
            return re.fullmatch(exp[: -len(" (regex)")], out, re.DOTALL) is not None
        except re.error:
            return False
    if exp == "Null" and out == "":
        return True
    return exp == out


def load_option_symbols() -> set[str]:
    path = ENGINE_DIR / "data" / "option_symbols.txt"
    if not path.exists():
        return set()
    return {line.strip() for line in path.read_text(encoding="utf-8").splitlines() if line.strip()}


def is_option_rule(arg: dict, option_symbols: set[str]) -> bool:
    if arg.get("kind") != "rule":
        return False
    lhs = arg.get("lhs")
    if not lhs:
        return True
    return lhs in option_symbols or lhs[0].isupper()


def list_is_iterator(arg: dict, other_identifiers: set[str], heading: bool) -> bool:
    if arg.get("kind") != "list":
        return False
    first = arg.get("first_ident")
    if not first:
        return False
    count = arg.get("items") or 0
    if count < 2 or count > 4:
        return False
    ids = set(arg.get("identifiers") or [])
    others = ids - {first}
    item_kinds = arg.get("item_kinds") or []
    # A list of bare identifiers is a variable list (`Solve[..., {x, y}]`), not
    # an iterator, unless its remaining names are bound-like placeholders.
    if (
        len(item_kinds) >= 2
        and all(kind == "symbol" for kind in item_kinds[1:])
        and not any(name in BOUND_WORDS for name in others)
    ):
        return False
    if first in other_identifiers:
        return True
    if heading:
        return any(item in BOUND_WORDS for item in others)
    return not others


def classify_call(args: list[dict], option_symbols: set[str], heading: bool):
    """Return (shape_key, slot_infos) with option-rule arguments removed.

    shape_key is a tuple of ('iterator', parts) / ('arg',) descriptors. All
    non-iterator positional slots share the `arg` descriptor. Their presentation
    role/name is decided from the witness arguments or the doc heading.
    """
    all_identifiers = set()
    for arg in args:
        all_identifiers.update(arg.get("identifiers") or [])
    shape = []
    slots = []
    for index, arg in enumerate(args):
        if not heading and is_option_rule(arg, option_symbols):
            continue
        others = set()
        for other_index, other in enumerate(args):
            if other_index != index and not (not heading and is_option_rule(other, option_symbols)):
                others.update(other.get("identifiers") or [])
        if list_is_iterator(arg, others, heading):
            parts = arg.get("items") or 0
            shape.append(("iterator", parts))
            slots.append({"kind": "iterator", "parts": parts, "arg": arg})
        else:
            shape.append(("arg",))
            slots.append({"kind": "arg", "arg": arg})
    return tuple(shape), slots


def iterator_name(variable: str, parts: int) -> str:
    var = variable or "x"
    if parts == 2:
        return "{" + var + ", max}"
    if parts == 3:
        return "{" + var + ", min, max}"
    if parts >= 4:
        return "{" + var + ", min, max, step}"
    return "{" + var + "}"


def unique_name(name: str, used: set[str]) -> str:
    if name not in used:
        used.add(name)
        return name
    n = 2
    while f"{name}{n}" in used:
        n += 1
    result = f"{name}{n}"
    used.add(result)
    return result


def build_example_form(shape, witness, iter_vars):
    """Build one form from example-derived witness data.

    witness: slot_examples (list of lists of str) and slot_infos (list of lists
    of arg dicts), parallel to the slots in `shape`.
    """
    used_names = set()
    slots = []
    for i, descriptor in enumerate(shape):
        examples = []
        for text in witness["slot_examples"][i]:
            if text not in examples:
                examples.append(text)
            if len(examples) >= MAX_SLOT_EXAMPLES:
                break
        if descriptor[0] == "iterator":
            infos = witness["slot_infos"][i]
            variable = next((info.get("first_ident") for info in infos if info.get("first_ident")), "")
            name = iterator_name(variable, descriptor[1])
            role = "iterator"
        else:
            infos = witness["slot_infos"][i]
            kinds = {info.get("kind") for info in infos}
            symbol_like = all(
                info.get("kind") == "symbol" or (info.get("kind") == "list" and info.get("all_symbols"))
                for info in infos
            )
            if kinds == {"list"} and all(info.get("all_numbers") for info in infos):
                base, role = "data", "data"
            elif symbol_like and i > 0:
                base, role = "vars", "symbol"
            elif kinds == {"list"}:
                base, role = "list", "list"
            elif kinds == {"number"}:
                base, role = "n", "number"
            else:
                role = "expression"
                mentions_iterator = any(set(info.get("identifiers") or []) & iter_vars for info in infos)
                base = "f" if mentions_iterator and i == 0 else "expr"
            name = unique_name(base, used_names)
        slots.append({"text": name, "role": role, "examples": examples})
    return {"slots": slots}


def heading_slot_role(raw: str, slot_info: dict) -> str:
    if slot_info["kind"] == "iterator":
        return "iterator"
    text = raw.strip()
    if text in {"n", "min", "max", "step"}:
        return "number"
    if text == "opts":
        return "options"
    if "->" in text or ":>" in text:
        return "option"
    if text.startswith("{") and text.endswith("}"):
        return "list"
    return "expression"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--docs", help="path to a Woxi checkout at the pinned commit")
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    args = parser.parse_args()

    ci = ensure_docs(args.docs)
    pages, examples, raw_headings, docs = scan_docs(ci)
    print(
        f"docs: {len(pages)} function heads, {len(examples)} wo examples, "
        f"{len(raw_headings)} headings, {len(docs)} documentation pages "
        f"({sum(len(blocks) for blocks in docs.values())} blocks)"
    )

    analyze = []
    evaluate = []
    for i, ex in enumerate(examples):
        if ex["head"]:
            analyze.append({"id": f"e{i}", "head": ex["head"], "code": ex["code"]})
        evaluate.append({"id": f"e{i}", "code": ex["code"]})
    for i, hd in enumerate(raw_headings):
        analyze.append(
            {
                "id": f"h{i}",
                "head": hd["head"],
                "code": f"{hd['head']}[{hd['args']}]",
            }
        )

    probe = run_probe(analyze, evaluate, sorted(pages.keys()))
    head_meta = {item["name"]: item for item in probe.get("heads", [])}
    analyzed = {item["id"]: item for item in probe["analyze"]}
    eval_results = {item["id"]: item for item in probe["evaluate"]}
    valid_example = {}
    for i, ex in enumerate(examples):
        res = eval_results.get(f"e{i}", {})
        valid_example[i] = output_matches(ex["expected"], res.get("output", ""), res.get("ok", False), res.get("error"))
    print(f"validated examples: {sum(valid_example.values())} / {len(examples)}")

    option_symbols = load_option_symbols()

    # Example-derived forms per head: shape -> witness data and call codes per shape.
    ex_forms = defaultdict(OrderedDict)
    ex_form_witness_calls = defaultdict(lambda: defaultdict(list))
    for i, ex in enumerate(examples):
        if not ex["head"] or not valid_example[i]:
            continue
        item = analyzed.get(f"e{i}")
        if not item:
            continue
        head = ex["head"]
        for call in item.get("calls", []):
            shape, slots = classify_call(call.get("args", []), option_symbols, heading=False)
            if not shape:
                continue
            witness = ex_forms[head].get(shape)
            if witness is None:
                witness = {
                    "slot_examples": [[] for _ in shape],
                    "slot_infos": [[] for _ in shape],
                    "calls": [],
                }
                ex_forms[head][shape] = witness
            code = call.get("code", "")
            slot_infos_for_call = [slot["arg"] for slot in slots]
            slot_texts_for_call = [slot["arg"].get("text", "") for slot in slots]
            if code and all(existing.get("code") != code for existing in witness["calls"]):
                witness["calls"].append(
                    {
                        "code": code,
                        "infos": slot_infos_for_call,
                        "texts": slot_texts_for_call,
                    }
                )
            for index, slot in enumerate(slots):
                text = slot["arg"].get("text", "")
                if text and text not in witness["slot_examples"][index]:
                    witness["slot_examples"][index].append(text)
                witness["slot_infos"][index].append(slot["arg"])
            if code and code not in ex_form_witness_calls[head][shape]:
                ex_form_witness_calls[head][shape].append(code)

    # Explicit doc headings (symbolic forms only).
    heading_forms = defaultdict(list)
    heading_parse_errors = 0
    for i, hd in enumerate(raw_headings):
        item = analyzed.get(f"h{i}")
        if not item or item.get("error"):
            heading_parse_errors += 1
            continue
        calls = item.get("calls", [])
        if not calls:
            heading_parse_errors += 1
            continue
        args_info = calls[0].get("args", [])
        # Reject concrete example headings (Factorial[5], GCD[12, 8], ...):
        # a symbolic form must contain at least one plain placeholder identifier
        # (not a known mathematical constant used in a concrete example).
        symbolic = any(
            arg.get("kind") == "symbol"
            and any(name not in KNOWN_CONSTANTS for name in (arg.get("identifiers") or []))
            or any(name not in KNOWN_CONSTANTS for name in (arg.get("identifiers") or []))
            for arg in args_info
        )
        if not symbolic:
            continue
        shape, slots = classify_call(args_info, option_symbols, heading=True)
        if not shape:
            continue
        # Keep the heading's spelling of each slot (options are not expected here).
        raw_parts = split_top_level(hd["args"])
        if len(raw_parts) != len(slots):
            raw_parts = [slot["arg"].get("text", "") for slot in slots]
        heading_forms[hd["head"]].append(
            {
                "shape": shape,
                "slots": slots,
                "raw_parts": raw_parts,
            }
        )

    print(f"heading parse failures: {heading_parse_errors}")
    print(f"heads with symbolic headings: {sorted(heading_forms)}")

    # Build forms per head.
    heads = OrderedDict()
    skipped_headings = 0
    for head in sorted(ex_forms.keys() | heading_forms.keys()):
        forms = []
        seen_shapes = set()
        headings = heading_forms.get(head, [])
        witness_map = ex_forms.get(head, {})
        iter_vars_for_head = set()
        for shape, witness in witness_map.items():
            for index, descriptor in enumerate(shape):
                if descriptor[0] == "iterator":
                    for arg in witness["slot_infos"][index]:
                        if arg.get("first_ident"):
                            iter_vars_for_head.add(arg["first_ident"])
        if headings:
            for heading in headings:
                shape = heading["shape"]
                if shape in seen_shapes:
                    continue
                witness = witness_map.get(shape)
                if witness is None:
                    skipped_headings += 1
                    continue
                seen_shapes.add(shape)
                used_names = set()
                slots = []
                roles = []
                for index, info in enumerate(heading["slots"]):
                    raw = (
                        heading["raw_parts"][index]
                        if index < len(heading["raw_parts"])
                        else info["arg"].get("text", "")
                    )
                    roles.append(heading_slot_role(raw, info))

                def compatible(call, roles=roles):
                    infos = call.get("infos", [])
                    if len(infos) != len(roles):
                        return False
                    for role, arg in zip(roles, infos):
                        if role == "number" and arg.get("kind") != "number":
                            return False
                        if role == "list" and arg.get("kind") != "list":
                            return False
                        if role == "symbol" and not (
                            arg.get("kind") == "symbol" or (arg.get("kind") == "list" and arg.get("all_symbols"))
                        ):
                            return False
                    return True

                calls = [call for call in witness.get("calls", []) if compatible(call)]
                if not calls:
                    skipped_headings += 1
                    continue
                for index, info in enumerate(heading["slots"]):
                    raw = (
                        heading["raw_parts"][index]
                        if index < len(heading["raw_parts"])
                        else info["arg"].get("text", "")
                    )
                    role = roles[index]
                    name = raw.strip()
                    if not name:
                        name = unique_name("expr", used_names)
                    else:
                        used_names.add(name)
                    slot_examples = []
                    for call in calls:
                        text = call["texts"][index] if index < len(call["texts"]) else ""
                        if text and text not in slot_examples:
                            slot_examples.append(text)
                        if len(slot_examples) >= MAX_SLOT_EXAMPLES:
                            break
                    slots.append({"text": name, "role": role, "examples": slot_examples})
                forms.append({"slots": slots})
            # Extra forms exercised by validated docs examples with iterators, when
            # the page's explicit headings do not mention them.
            for shape, witness in witness_map.items():
                if shape in seen_shapes or not any(d[0] == "iterator" for d in shape):
                    continue
                if len(forms) >= MAX_FORMS_PER_FUNCTION:
                    break
                seen_shapes.add(shape)
                forms.append(build_example_form(shape, witness, iter_vars_for_head))
        else:
            for shape, witness in witness_map.items():
                if len(forms) >= MAX_FORMS_PER_FUNCTION:
                    break
                forms.append(build_example_form(shape, witness, iter_vars_for_head))
        if forms:
            # A form whose trailing iterator slots can repeat without bound is
            # confirmed programmatically by the pinned Woxi engine: the head has an
            # open argument count, takes no options, and its docs form starts with a
            # positional slot followed only by iterators (Table's multi-dimensional
            # form). The client extends this form for calls with more iterators.
            # No examples are invented for the synthesized slots.
            meta = head_meta.get(head, {})
            arity = meta.get("arity")
            if not meta.get("takes_options", False) and isinstance(arity, list) and arity[1] is None:
                for form in forms:
                    slots = form["slots"]
                    if (
                        len(slots) >= 3
                        and slots[0]["role"] != "iterator"
                        and all(slot["role"] == "iterator" for slot in slots[1:])
                    ):
                        form["repeat"] = True
            heads[head] = forms

    # Validate and choose examples that belong to validated doc examples.
    call_order = OrderedDict()  # head -> list of call code strings in doc order
    for i, ex in enumerate(examples):
        if not ex["head"] or not valid_example[i]:
            continue
        item = analyzed.get(f"e{i}")
        if not item:
            continue
        head = ex["head"]
        codes = call_order.setdefault(head, [])
        for call in item.get("calls", []):
            code = call.get("code", "")
            if code and code not in codes:
                codes.append(code)

    all_codes = []
    seen_codes = set()
    for codes in call_order.values():
        for code in codes:
            if code not in seen_codes:
                seen_codes.add(code)
                all_codes.append(code)
    print(f"unique extracted calls to validate: {len(all_codes)}")
    second = run_probe([], [{"id": str(i), "code": code} for i, code in enumerate(all_codes)])
    call_eval = {}
    for i, code in enumerate(all_codes):
        res = second["evaluate"][i]
        if res.get("ok"):
            call_eval[code] = res.get("output", "")
    print(f"evaluated ok: {len(call_eval)} / {len(all_codes)}")

    # Per-function examples: one per form first, then fill from doc order.
    examples_out = OrderedDict()
    for head in heads:
        ordered = []
        # First witness call of each form shape, in form order.
        witness_shapes = list(ex_forms.get(head, {}).keys())
        for shape in witness_shapes:
            for code in ex_form_witness_calls.get(head, {}).get(shape, []):
                if (
                    code in call_eval
                    and normalize_output(call_eval[code]).strip() not in ("", "Null")
                    and code not in ordered
                ):
                    ordered.append(code)
                    break
        for code in call_order.get(head, []):
            if len(ordered) >= MAX_EXAMPLES_PER_FUNCTION:
                break
            if code not in call_eval or code in ordered:
                continue
            if normalize_output(call_eval[code]).strip() in ("", "Null"):
                continue
            ordered.append(code)
        if ordered:
            examples_out[head] = ordered[:MAX_EXAMPLES_PER_FUNCTION]

    out = OrderedDict(
        [
            (
                "source",
                {
                    "repo": WOXI_REPO,
                    "tag": WOXI_TAG,
                    "commit": WOXI_COMMIT,
                    "license": WOXI_LICENSE,
                },
            ),
            ("heads", heads),
            ("examples", examples_out),
            ("docs", docs),
        ]
    )
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")
    print(
        f"wrote {out_path}: {len(heads)} heads, {sum(len(v) for v in heads.values())} forms, "
        f"{len(examples_out)} heads with examples ({sum(len(v) for v in examples_out.values())} examples), "
        f"{len(docs)} doc pages ({sum(len(v) for v in docs.values())} blocks), "
        f"{out_path.stat().st_size} bytes"
    )
    print(f"heads with forms: {len(heads)} / {len(pages)} documented heads")
    print(f"repeatable iterator forms: {sum(1 for forms in heads.values() for form in forms if form.get('repeat'))}")
    print(f"skipped headings without matching validated example: {skipped_headings}")


if __name__ == "__main__":
    main()
