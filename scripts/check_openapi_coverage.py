#!/usr/bin/env python3
"""Verify that every operation in the Actos backend OpenAPI spec is implemented
in this Rust SDK or explicitly listed in OMITTED_ENDPOINTS."""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
import urllib.request

DEFAULT_SPEC_URL = (
    "https://raw.githubusercontent.com/actos-dev/backend/main/docs/openapi.json"
)
HTTP_METHODS = ("get", "post", "put", "patch", "delete")

# Deliberate omissions keyed by (METHOD, /normalized/path) -> reason.
# Keep this list minimal; remove entries as soon as SDK methods are added.
OMITTED_ENDPOINTS: dict[tuple[str, str], str] = {}

FORMAT_VAR_RE = re.compile(r'let\s+(\w+)\s*=\s*format!\("(/[^"]+)"')
LITERAL_VAR_RE = re.compile(r'let\s+(\w+)\s*=\s*"(/[^"]+)"')
DIRECT_REQ_RE = re.compile(
    r'\.request\(\s*Method::(\w+)\s*,\s*"(/[^"]+)"', re.MULTILINE | re.DOTALL
)
VAR_REQ_RE = re.compile(
    r"\.request\(\s*Method::(\w+)\s*,\s*&?(\w+)\s*\)", re.MULTILINE | re.DOTALL
)
METHOD_PARAM_REQ_RE = re.compile(
    r'\.request\(\s*(\w+)\s*,\s*"(/[^"]+)"', re.MULTILINE | re.DOTALL
)
CONVENIENCE_REQ_RE = re.compile(
    r'transport\.(get|post|put|patch|delete)\(\s*"(/[^"]+)"', re.MULTILINE | re.DOTALL
)
HELPER_CALL_RE = re.compile(r"self\.(\w+)\(\s*Method::(\w+)\b")
HELPER_DEF_RE = re.compile(
    r"\bfn\s+(\w+)\s*\([^)]*\b(\w+)\s*:\s*Method\b", re.MULTILINE | re.DOTALL
)


def normalize_path(path: str) -> str:
    return re.sub(r"\{[^}]+\}", "{}", path)


def load_spec(spec_path: str | None, spec_url: str) -> dict:
    if spec_path:
        return json.loads(pathlib.Path(spec_path).read_text(encoding="utf-8"))
    req = urllib.request.Request(
        spec_url, headers={"User-Agent": "actos-rust-openapi-check"}
    )
    with urllib.request.urlopen(req, timeout=30) as resp:
        return json.loads(resp.read().decode("utf-8"))


def extract_spec_ops(spec: dict) -> dict[tuple[str, str], tuple[str, str]]:
    ops: dict[tuple[str, str], tuple[str, str]] = {}
    for raw_path, methods in spec.get("paths", {}).items():
        if not isinstance(methods, dict):
            continue
        for method in methods:
            if method.lower() in HTTP_METHODS:
                key = (method.upper(), normalize_path(raw_path))
                ops[key] = (method.upper(), raw_path)
    return ops


def extract_helper_paths(text: str) -> dict[str, set[str]]:
    """Find helper methods taking a `Method` parameter and returning the paths they hit."""
    helpers: dict[str, set[str]] = {}
    defs = list(HELPER_DEF_RE.finditer(text))
    for idx, match in enumerate(defs):
        fn_name = match.group(1)
        param_name = match.group(2)
        start = match.start()
        end = defs[idx + 1].start() if idx + 1 < len(defs) else len(text)
        body = text[start:end]
        paths: set[str] = set()
        for req in METHOD_PARAM_REQ_RE.finditer(body):
            if req.group(1) == param_name:
                paths.add(normalize_path(req.group(2)))
        if paths:
            helpers[fn_name] = paths
    return helpers


def extract_sdk_ops(src_dir: pathlib.Path) -> set[tuple[str, str]]:
    ops: set[tuple[str, str]] = set()
    for rs_file in sorted(src_dir.glob("*.rs")):
        text = rs_file.read_text(encoding="utf-8")
        helpers = extract_helper_paths(text)

        for match in DIRECT_REQ_RE.finditer(text):
            ops.add((match.group(1).upper(), normalize_path(match.group(2))))

        for match in CONVENIENCE_REQ_RE.finditer(text):
            ops.add((match.group(1).upper(), normalize_path(match.group(2))))

        for match in HELPER_CALL_RE.finditer(text):
            helper_name, method = match.group(1), match.group(2).upper()
            for helper_path in helpers.get(helper_name, ()):
                ops.add((method, helper_path))

        # Track nearest path binding before each `.request(Method::X, &var)` call.
        lines = text.splitlines()
        last_var: dict[str, str] = {}
        for i, line in enumerate(lines):
            m_fmt = FORMAT_VAR_RE.search(line)
            if m_fmt:
                last_var[m_fmt.group(1)] = normalize_path(m_fmt.group(2))
            m_lit = LITERAL_VAR_RE.search(line)
            if m_lit:
                last_var[m_lit.group(1)] = normalize_path(m_lit.group(2))

            chunk = " ".join(lines[i : i + 5])
            if ".request(" in line:
                m_var = VAR_REQ_RE.search(chunk)
                if m_var and m_var.group(2) in last_var:
                    ops.add((m_var.group(1).upper(), last_var[m_var.group(2)]))
                m_dir = DIRECT_REQ_RE.search(chunk)
                if m_dir:
                    ops.add((m_dir.group(1).upper(), normalize_path(m_dir.group(2))))

    return ops


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--spec",
        help="Path to a local OpenAPI JSON file (defaults to fetching backend main).",
    )
    parser.add_argument(
        "--spec-url",
        default=DEFAULT_SPEC_URL,
        help="URL to fetch OpenAPI JSON from when --spec is not given.",
    )
    parser.add_argument(
        "--src",
        default="src/resources",
        help="Directory containing Rust SDK resource modules.",
    )
    args = parser.parse_args()

    spec = load_spec(args.spec, args.spec_url)
    spec_ops = extract_spec_ops(spec)
    sdk_ops = extract_sdk_ops(pathlib.Path(args.src))

    omitted_norm = {
        (method.upper(), normalize_path(path)): reason
        for (method, path), reason in OMITTED_ENDPOINTS.items()
    }

    covered = sorted(k for k in spec_ops if k in sdk_ops)
    omitted = sorted(k for k in spec_ops if k not in sdk_ops and k in omitted_norm)
    missing = sorted(
        spec_ops[k] for k in spec_ops if k not in sdk_ops and k not in omitted_norm
    )
    stale_omissions = sorted(
        k for k in omitted_norm if k in sdk_ops or k not in spec_ops
    )

    print(
        f"OpenAPI operations: {len(spec_ops)} total, "
        f"{len(covered)} covered, {len(omitted)} deliberately omitted, "
        f"{len(missing)} missing."
    )

    if omitted:
        print("\nDeliberately omitted:")
        for key in omitted:
            method, raw_path = spec_ops[key]
            print(f"  {method:6} {raw_path}  ({omitted_norm[key]})")

    if missing:
        print("\nMissing SDK methods (add a method or justify in OMITTED_ENDPOINTS):")
        for method, raw_path in missing:
            print(f"  {method:6} {raw_path}")

    if stale_omissions:
        print("\nStale OMITTED_ENDPOINTS entries (now implemented or removed):")
        for method, path in stale_omissions:
            print(f"  {method:6} {path}")

    return 1 if (missing or stale_omissions) else 0


if __name__ == "__main__":
    sys.exit(main())
