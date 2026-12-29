#!/usr/bin/env python3
"""Check that the formal verify jobs stay isolated from the proof-building jobs.

Spec 009 NFR-SEC-009-001. `formal-build` runs project proof code, so nothing it
reports is a verdict; `formal-verify` is the verdict and must re-check the export
on a fresh runner. For `formal-verify` in `.github/workflows/ci.yml` and
`.github/workflows/formal.yml` this script checks, following local composite
actions and every `mise run <task>` transitively (depends, depends_post, wait_for,
`{ task = ... }` run entries, file tasks):

* the job runs on a GitHub-hosted `ubuntu-*` runner, without `container`/`services`;
* no cache (no cache action, `with.cache` is the literal `false`);
* only allow-listed actions; downloaded artifacts land under `runner.temp`;
* nothing builds or elaborates a proof: no `lake` (except `lake exe cache get`),
  `lean`, `elan`, `cargo`, and no task `formal`, `formal:build` or `formal:diff`;
* the gate script `check-gate.sh` is only called with `verify` as its first argument;
* no secrets, `github.token` or output of the build job.

`formal-extract-verify` in `.github/workflows/formal.yml`, the L3 verdict over what `formal-extract`
built, follows the same rules and may also run the two L3 fetch scripts, and `check-axioms.sh` with
`verify` as its first argument. Since it trusts relative script paths, that job also must not set
`defaults`, `working-directory`, `shell`, `BASH_ENV` or `continue-on-error` (except on the artifact
download, whose absence the check step reports), and its run steps must not `cd`.

An unresolved task fails. The script first checks itself: every forbidden sample
below must be reported and the clean sample must pass.

Limits. The scan is a heuristic over command text; a complete scan is undecidable.
This is a contributor guardrail, not a trust boundary (a PR can edit this script).
These forms are not seen:

* scripts that a step or task calls (`bash scripts/build.sh`, `python tool.py`,
  `./x.sh`): their bodies are not opened, so a `lake build` inside is missed;
* commands assembled at run time (`eval`, `$(...)`, `sh -c "$CMD"`, text built from
  files or downloads);
* shell variable and quoting tricks (`L=lake; $L build`, `l""ake`, aliases, functions);
* binaries reached through a path the rules do not name (path-qualified forms such as
  `~/.elan/bin/lake` are caught only by the path-qualified rule).

Decision: repository scripts that steps or tasks run are not followed, not even one
level deep. A partial descent gives false assurance (the next level stays invisible),
so review of such scripts is the backstop.

Usage: check-formal-isolation.py [--repo-root DIR]
Exit status: 0 when every job passes, 1 on a violation, 2 on a usage or parse error.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import re
import shlex
import sys
import tomllib
from collections import defaultdict, deque
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import cast

import fast_yaml

JOB = "formal-verify"
L3_JOB = "formal-extract-verify"
TARGETS = (
    (".github/workflows/ci.yml", JOB),
    (".github/workflows/formal.yml", JOB),
    (".github/workflows/formal.yml", L3_JOB),
)
L3_SCRIPTS = "formal/Extracted/scripts/"
L3_FETCH_SCRIPTS = frozenset({L3_SCRIPTS + "fetch-tools.sh", L3_SCRIPTS + "fetch-mathlib.sh"})
L3_VERIFY_SCRIPT = L3_SCRIPTS + "check-axioms.sh"
L3_STARTUP_FILE = re.compile(r"\bBASH_ENV\b")
L3_CHANGE_DIR = re.compile(
    r"(?:^\s*|[;&|({]\s*|\b(?:then|do|else|builtin|command)\s+)(?:cd|pushd)\b", re.MULTILINE
)
ALLOWED_ACTIONS = frozenset(
    {
        "actions/checkout",
        "actions/download-artifact",
        "actions/upload-artifact",
        "jdx/mise-action",
    }
)
CACHE_REQUIRED_ACTIONS = frozenset({"jdx/mise-action"})
FORBIDDEN_TASKS = frozenset({"formal", "formal:build", "formal:diff", "formal:extract"})
MISE_CONFIG_DIRS = (".", ".config", ".mise", "mise", ".config/mise")
CONF_D_DIRS = (".config/mise/conf.d", "mise/conf.d", ".mise/conf.d", ".config/mise.d")
FILE_TASK_DIRS = (
    ".config/mise/tasks",
    "mise-tasks",
    ".mise-tasks",
    ".mise/tasks",
    "mise/tasks",
)
MAX_ACTION_DEPTH = 5

WORD = r"(?:(?<![\w.:-])|(?<=:-)){}(?![\w.-])"
FORBIDDEN_COMMANDS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(WORD.format("lake") + r"(?!\s+exe\s+cache\s+get\b)"), "builds with lake"),
    (re.compile(WORD.format("lean")), "runs lean"),
    (re.compile(WORD.format("elan")), "runs elan"),
    (re.compile(WORD.format("cargo")), "runs cargo"),
)
FORBIDDEN_TEXT: tuple[tuple[re.Pattern[str], str], ...] = (
    (
        re.compile(r"\bsecrets\b|\bgithub\s*(?:\.\s*token\b|\[)"),
        "uses a secret or the github token",
    ),
    (
        re.compile(r"needs\.formal-(?:build|extract)\.outputs"),
        "reads an output of a job that builds proofs",
    ),
)
MISE_CALL = re.compile(r"(?<![\w./-])mise\b([^\n;&|]*)")
MISE_BUILTINS = frozenset(
    {
        "install",
        "i",
        "exec",
        "x",
        "env",
        "current",
        "ls",
        "list",
        "version",
        "trust",
        "settings",
        "set",
        "where",
        "which",
        "lock",
        "doctor",
        "activate",
        "use",
        "tool",
        "config",
        "cfg",
        "watch",
    }
)
INTERPRETER_CALL = re.compile(
    r"(?:^|[;&|(]\s*|\bxargs\s+|\bexec\s+)(?:\w+=\S*\s+)*"
    r"(?:(?:\S*/)?(?:bash|sh|zsh|python3?)|source|\.|uv\s+run)\s+(?:-\S+\s+)*(\S+)([^\n;&|]*)",
    re.MULTILINE,
)
OPAQUE_EXECUTION = re.compile(r"\beval\b|(?:bash|sh|zsh)\s+-\w*c\b|`|\|\s*(?:ba|z)?sh\b")
LOCAL_SCRIPT = re.compile(r"(?:^|[;&|(]\s*)(?:\w+=\S*\s+)*\.{0,2}/[\w./-]+", re.MULTILINE)
ALLOWED_EXPRESSIONS = frozenset({"runner.temp", "runner.os"})
VALUE_FLAGS = frozenset(
    {"-j", "--jobs", "-C", "--cd", "-E", "--env", "-o", "--output", "-t", "--tool"}
)
GATE_CALL = re.compile(r"check-gate\.sh\b([^\n;&|]*)")
FILE_TASK_HEADER = re.compile(
    r"^#\s*\[?MISE\]?\s+(depends|depends_post|wait_for)\s*=\s*(.+)$", re.MULTILINE
)
EXPRESSION = re.compile(r"\$\{\{\s*(.*?)\s*\}\}", re.DOTALL)


ActionReader = Callable[[str], dict[str, object] | None]


class ParseError(Exception):
    """A workflow or mise file that cannot be read."""


@dataclass(frozen=True)
class Task:
    """One mise task: shell bodies to scan and the tasks it pulls in."""

    name: str
    bodies: tuple[str, ...]
    edges: tuple[str, ...]
    files: tuple[str, ...] = ()


@dataclass
class Mise:
    """The tasks of every mise config a job loads."""

    tasks: dict[str, list[Task]] = field(default_factory=dict)

    def add(self, name: str, task: Task) -> None:
        """Keep every definition: which config wins is mise's business, so all are checked."""
        self.tasks.setdefault(name, []).append(task)

    def resolve(self, name: str) -> list[Task]:
        if name in self.tasks:
            return list(self.tasks[name])
        if any(c in name for c in "*?["):
            return [t for n, ts in self.tasks.items() if fnmatch.fnmatchcase(n, name) for t in ts]
        return []


@dataclass
class Check:
    """Violations of one job, with the tasks it reached and how each was called."""

    where: str
    mise: Mise
    read_action: ActionReader
    repo_files: RepoFiles
    job: str = JOB
    violations: list[str] = field(default_factory=list)
    gate_args: dict[str, set[str | None]] = field(default_factory=lambda: defaultdict(set))
    gate_tasks: set[str] = field(default_factory=set)
    queue: deque[tuple[str, str | None]] = field(default_factory=deque)

    def fail(self, message: str) -> None:
        self.violations.append(f"{self.where}: {message}")


def as_dict(value: object) -> dict[str, object]:
    return cast("dict[str, object]", value) if isinstance(value, dict) else {}


def as_list(value: object) -> list[object]:
    return cast("list[object]", value) if isinstance(value, list) else []


def literal_false(value: object) -> bool:
    return value is False or (isinstance(value, str) and value.strip().lower() == "false")


def task_name(entry: object) -> str | None:
    if isinstance(entry, str):
        parts = entry.split()
        return parts[0] if parts else None
    if isinstance(entry, list) and entry and isinstance(entry[0], str):
        return task_name(entry[0])
    if isinstance(entry, dict):
        return task_name(cast("dict[str, object]", entry).get("task"))
    return None


def task_names(entries: object) -> list[str]:
    items = entries if isinstance(entries, list) else [entries]
    return [n for n in (task_name(e) for e in items) if n is not None]


def parse_task(name: str, raw: object) -> Task:
    if isinstance(raw, str):
        return Task(name, (raw,), ())
    table = as_dict(raw)
    bodies: list[str] = []
    edges: list[str] = []
    files: list[str] = [table["file"]] if isinstance(table.get("file"), str) else []
    run = table.get("run")
    for entry in run if isinstance(run, list) else [run]:
        if isinstance(entry, str):
            bodies.append(entry)
        elif isinstance(entry, dict):
            item = cast("dict[str, object]", entry)
            edges += task_names(item.get("task")) + task_names(item.get("tasks"))
            if isinstance(item.get("file"), str):
                files.append(str(item["file"]))
    for key in ("depends", "depends_post", "wait_for"):
        edges += task_names(table.get(key))
    return Task(name, tuple(bodies), tuple(edges), tuple(files))


def load_toml_tasks(text: str, source: str, mise: Mise, repo_files: RepoFiles) -> None:
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as err:
        raise ParseError(f"{source}: {err}") from err
    for name, raw in as_dict(data.get("tasks")).items():
        mise.add(name, parse_task(name, raw))
    for include in as_list(as_dict(data.get("task_config")).get("includes")):
        if isinstance(include, str):
            load_include(include, mise, repo_files)


def load_include(include: str, mise: Mise, repo_files: RepoFiles) -> None:
    if include.endswith(".toml"):
        text = repo_files.read(include)
        if text is None:
            raise ParseError(f"task include {include} not found")
        for name, raw in as_dict(tomllib.loads(text)).items():
            if isinstance(raw, dict | str) and name not in ("tasks", "task_config", "tools", "env"):
                mise.add(name, parse_task(name, raw))
        load_toml_tasks(text, include, mise, repo_files)
    else:
        load_file_task_dir(include, mise, repo_files)


def load_file_task_dir(directory: str, mise: Mise, repo_files: RepoFiles) -> None:
    prefix = directory.rstrip("/") + "/"
    for path in repo_files.list(prefix):
        text = repo_files.read(path)
        if text is None:
            continue
        relative = path.removeprefix(prefix)
        edges = [n for m in FILE_TASK_HEADER.finditer(text) for n in header_names(m[2])]
        task = Task(relative.replace("/", ":"), (text,), tuple(edges))
        mise.add(task.name, task)
        stem = task.name.rsplit(".", 1)[0] if "." in relative.rsplit("/", 1)[-1] else None
        if stem:
            mise.add(stem, task)


def header_names(rhs: str) -> list[str]:
    try:
        return task_names(tomllib.loads(f"x = {rhs}")["x"])
    except tomllib.TOMLDecodeError:
        return []


CONFIG_NAME = re.compile(r"\.?(?:mise|config)(?:\..+)?\.toml")


def load_mise(repo_files: RepoFiles) -> Mise:
    """Load every mise config and env variant: the checker does not guess MISE_ENV or precedence."""
    mise = Mise()
    for directory in MISE_CONFIG_DIRS:
        for name in repo_files.names(directory):
            if CONFIG_NAME.fullmatch(name):
                path = f"{directory}/{name}".removeprefix("./")
                load_toml_tasks(repo_files.read(path) or "", path, mise, repo_files)
    for directory in CONF_D_DIRS:
        for name in repo_files.names(directory):
            if name.endswith(".toml"):
                path = f"{directory}/{name}"
                load_toml_tasks(repo_files.read(path) or "", path, mise, repo_files)
    for directory in FILE_TASK_DIRS:
        load_file_task_dir(directory, mise, repo_files)
    return mise


class RepoFiles:
    """Read-only view of the repository files the check needs."""

    def __init__(self, root: Path | None, files: dict[str, str] | None = None) -> None:
        self.root = root
        self.files = files or {}

    def read(self, path: str) -> str | None:
        if self.root is None:
            return self.files.get(path)
        candidate = self.root / path
        return candidate.read_text(encoding="utf-8") if candidate.is_file() else None

    def names(self, directory: str) -> list[str]:
        """File names directly inside `directory` (`.` is the repository root)."""
        prefix = "" if directory == "." else directory.rstrip("/") + "/"
        if self.root is None:
            found = (p.removeprefix(prefix) for p in self.files if p.startswith(prefix))
            return sorted(n for n in found if "/" not in n)
        base = self.root / directory
        return sorted(f.name for f in base.iterdir() if f.is_file()) if base.is_dir() else []

    def list(self, prefix: str) -> list[str]:
        if self.root is None:
            return sorted(p for p in self.files if p.startswith(prefix))
        base = self.root / prefix
        if not base.is_dir():
            return []
        return sorted(p.relative_to(self.root).as_posix() for p in base.rglob("*") if p.is_file())


def parse_yaml(text: str, source: str) -> dict[str, object]:
    try:
        return as_dict(fast_yaml.safe_load(text))
    except fast_yaml.YAMLError as err:
        raise ParseError(f"{source}: {err}") from err


def scan_mise_runs(text: str, check: Check) -> None:
    flat = text.replace("\\\n", " ")
    for match in MISE_CALL.finditer(flat):
        try:
            tokens = shlex.split(match[1])
        except ValueError:
            check.fail(f"cannot parse the mise command line: {match[0].strip()}")
            continue
        words = [t for t in tokens if not t.startswith("-")]
        head = words[0] if words else None
        if head == "tasks" and len(words) > 1 and words[1] in ("run", "r"):
            tokens = tokens[tokens.index("run" if words[1] == "run" else "r") + 1 :]
        elif head in ("run", "r"):
            tokens = tokens[tokens.index(head) + 1 :]
        elif head is None or head in MISE_BUILTINS or head == "tasks":
            continue
        else:
            tokens = tokens[tokens.index(head) :]
        before, dashes, after = _split_dashes(tokens)
        first_arg = after[0] if dashes and after else None
        for group in _task_groups(before):
            check.queue.append((group, first_arg))


def _split_dashes(tokens: list[str]) -> tuple[list[str], bool, list[str]]:
    if "--" in tokens:
        index = tokens.index("--")
        return tokens[:index], True, tokens[index + 1 :]
    return tokens, False, []


def _task_groups(tokens: list[str]) -> list[str]:
    names: list[str] = []
    expect_name = True
    skip_value = False
    for token in tokens:
        if skip_value:
            skip_value = False
        elif token == ":::":
            expect_name = True
        elif token.startswith("-"):
            skip_value = token in VALUE_FLAGS
        elif expect_name:
            names.append(token)
            expect_name = False
    return names


def scan_shell(text: str, check: Check, task: str | None) -> None:
    dequoted = re.sub(r"[\"'\\]", "", text)
    for pattern, reason in FORBIDDEN_COMMANDS:
        if pattern.search(text) or pattern.search(dequoted):
            check.fail(f"{reason}: {_snippet(dequoted, pattern)}")
    scan_execution(dequoted, check, task)
    for gate in GATE_CALL.finditer(text):
        if task is not None:
            check.gate_tasks.add(task)
        else:
            arg = _first_word(gate[1])
            if arg != "verify":
                check.fail(
                    f"check-gate.sh without `verify` as the first argument: {gate[0].strip()}"
                )
    scan_mise_runs(text, check)


def scan_execution(text: str, check: Check, task: str | None) -> None:
    if OPAQUE_EXECUTION.search(text):
        check.fail(
            "opaque execution (eval, `sh -c`, backticks, pipe into a shell) cannot be checked"
        )
    for call in INTERPRETER_CALL.finditer(text):
        if not (call[1].endswith("check-gate.sh") or allowed_l3_call(call[1], call[2], check.job)):
            check.fail(f"runs a script the check does not follow: {call[0].strip()}")
    for call in LOCAL_SCRIPT.finditer(text):
        check.fail(f"runs a script the check does not follow: {call[0].strip()}")
    if task is None:
        for expression in EXPRESSION.finditer(text):
            if expression[1] not in ALLOWED_EXPRESSIONS:
                check.fail(f"expression `{expression[0]}` in a run step is not on the allow-list")


def allowed_l3_call(script: str, arguments: str, job: str) -> bool:
    if job != L3_JOB:
        return False
    if script == L3_VERIFY_SCRIPT:
        return _first_word(arguments) == "verify"
    return script in L3_FETCH_SCRIPTS


def _first_word(text: str) -> str | None:
    words = text.split()
    return words[0] if words else None


def _snippet(text: str, pattern: re.Pattern[str]) -> str:
    match = pattern.search(text)
    assert match is not None
    start = text.rfind("\n", 0, match.start()) + 1
    end = text.find("\n", match.end())
    return text[start : end if end >= 0 else len(text)].strip()


def check_step(step: dict[str, object], check: Check, depth: int) -> None:
    serialized = json.dumps(step, default=str)
    for pattern, reason in FORBIDDEN_TEXT:
        if pattern.search(serialized):
            check.fail(f"step `{step.get('name') or step.get('uses') or step.get('run')}` {reason}")
    if check.job == L3_JOB:
        check_l3_step(step, check, depth)
    uses = step.get("uses")
    run = step.get("run")
    if isinstance(run, str):
        scan_shell(run, check, None)
    if isinstance(uses, str):
        check_uses(uses, as_dict(step.get("with")), check, depth)


def check_l3_step(step: dict[str, object], check: Check, depth: int) -> None:
    """Reject what would change which file a relative script path of the L3 job runs."""
    label = step.get("name") or step.get("uses") or step.get("run")
    uses = str(step.get("uses", ""))
    run = step.get("run")
    problems: list[str] = []
    if L3_STARTUP_FILE.search(json.dumps(step, default=str)):
        problems.append("uses BASH_ENV")
    if "working-directory" in step:
        problems.append("sets working-directory")
    # A composite action must name a shell.
    if "shell" in step and not (depth and step["shell"] == "bash"):
        problems.append("sets shell")
    if "continue-on-error" in step and uses.split("@", 1)[0] != "actions/download-artifact":
        problems.append("sets continue-on-error")
    if isinstance(run, str) and L3_CHANGE_DIR.search(re.sub(r"[\"'\\]", "", run)):
        problems.append("changes the directory")
    for problem in problems:
        check.fail(f"step `{label}` {problem}")


def check_uses(uses: str, inputs: dict[str, object], check: Check, depth: int) -> None:
    if uses.startswith("./"):
        check_local_action(uses, check, depth)
        return
    action = uses.split("@", 1)[0]
    if action not in ALLOWED_ACTIONS:
        check.fail(f"action `{action}` is not on the isolation allow-list")
        return
    caches = "cache" in inputs or action in CACHE_REQUIRED_ACTIONS
    if caches and not literal_false(inputs.get("cache")):
        check.fail(f"action `{action}` must set `cache: false` as a literal")
    if action == "actions/download-artifact":
        check_download_path(inputs.get("path"), check)


def check_download_path(path: object, check: Check) -> None:
    ok = isinstance(path, str) and path.startswith("${{ runner.temp }}/") and ".." not in path
    if not ok:
        check.fail(f"download-artifact path must be under `${{{{ runner.temp }}}}/`: {path!r}")


def check_local_action(uses: str, check: Check, depth: int) -> None:
    if depth >= MAX_ACTION_DEPTH:
        check.fail(f"local action nesting is too deep at {uses}")
        return
    action = check.read_action(uses)
    if action is None:
        check.fail(f"local action {uses} cannot be read")
        return
    for step in as_list(as_dict(action.get("runs")).get("steps")):
        check_step(as_dict(step), check, depth + 1)


def check_job(
    workflow: dict[str, object],
    where: str,
    repo_files: RepoFiles,
    read_action: ActionReader,
    name: str = JOB,
) -> list[str]:
    job = as_dict(as_dict(workflow.get("jobs")).get(name))
    check = Check(where, Mise(), read_action, repo_files, name)
    if not job:
        check.fail(f"job `{name}` not found")
        return check.violations
    runs_on = job.get("runs-on")
    if not (isinstance(runs_on, str) and runs_on.startswith("ubuntu-")):
        check.fail(f"runs-on must be a GitHub-hosted ubuntu-* runner, got {runs_on!r}")
    for key in ("container", "services"):
        if key in job:
            check.fail(f"`{key}` is not allowed")
    if name == L3_JOB:
        for key in ("defaults", "continue-on-error"):
            if key in job:
                check.fail(f"job sets `{key}`")
        if "defaults" in workflow:
            check.fail("the workflow sets `defaults`")
    for source in (as_dict(workflow.get("env")), as_dict(job.get("env"))):
        if name == L3_JOB and L3_STARTUP_FILE.search(json.dumps(source, default=str)):
            check.fail("env uses BASH_ENV")
        for pattern, reason in FORBIDDEN_TEXT:
            if pattern.search(json.dumps(source, default=str)):
                check.fail(f"env {reason}")
    steps = [as_dict(s) for s in as_list(job.get("steps"))]
    check.mise = load_mise(repo_files)
    for step in steps:
        check_step(step, check, 0)
    walk_tasks(check)
    return check.violations


def walk_tasks(check: Check) -> None:
    seen: set[int] = set()
    while check.queue:
        name, first_arg = check.queue.popleft()
        tasks = check.mise.resolve(name)
        if not tasks:
            check.fail(f"mise task `{name}` cannot be resolved")
            continue
        if name in FORBIDDEN_TASKS:
            check.fail(f"mise task `{name}` builds proofs and must not be reached")
        for task in tasks:
            check.gate_args[task.name].add(first_arg)
            if id(task) in seen:
                continue
            seen.add(id(task))
            for body in task.bodies:
                scan_shell(body, check, task.name)
            for path in task.files:
                body = check.repo_files.read(path)
                if body is None:
                    check.fail(f"task `{task.name}` file `{path}` cannot be read")
                else:
                    scan_shell(body, check, task.name)
            check.queue.extend((edge, None) for edge in task.edges)
    for name in sorted(check.gate_tasks):
        bad = check.gate_args[name] - {"verify"}
        if bad:
            check.fail(
                f"mise task `{name}` runs check-gate.sh but is also reached without `verify` as its first argument"
            )


# Self-check samples ---------------------------------------------------------

CLEAN_JOB = """
name: sample
env: {MISE_TASK_RUN_AUTO_INSTALL: "false"}
jobs:
  formal-verify:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@0000000000000000000000000000000000000000
      - uses: ./.github/actions/setup-mise
      - uses: actions/download-artifact@0000000000000000000000000000000000000000
        with:
          path: ${{ runner.temp }}/formal-proofs
      - run: mise run formal:gate -- verify --formal-dir formal
"""
CLEAN_ACTION = """
runs:
  using: composite
  steps:
    - uses: jdx/mise-action@0000000000000000000000000000000000000000
      with:
        cache: false
"""
CLEAN_MISE = """
[tasks."formal:fetch-gate"]
run = "git fetch origin"
[tasks."formal:gate"]
depends = ["formal:fetch-gate"]
run = "bash .local/formal-gate/check-gate.sh"
[tasks."formal:build"]
run = "lake build --wfail"
[tasks."formal:diff"]
run = "cargo test"
[tasks."formal:extract"]
run = "bash formal/Extracted/scripts/extract.sh"
[tasks.formal]
run = [{ task = "formal:build" }, { task = "formal:diff" }]
"""
L3_CALL = f"bash {L3_VERIFY_SCRIPT} verify --export x"
CLEAN_L3_JOB = (
    CLEAN_JOB.replace("  formal-verify:", "  formal-extract-verify:")
    .replace(
        "mise run formal:gate -- verify --formal-dir formal",
        f"bash {L3_SCRIPTS}fetch-tools.sh && {L3_CALL}",
    )
    .replace(
        "      - uses: actions/download-artifact@",
        "      - continue-on-error: true\n        uses: actions/download-artifact@",
    )
)


@dataclass(frozen=True)
class Sample:
    """A job variation that must be rejected (or accepted, when `clean`)."""

    name: str
    job: str = CLEAN_JOB
    mise: str = CLEAN_MISE
    action: str = CLEAN_ACTION
    extra_files: tuple[tuple[str, str], ...] = ()
    clean: bool = False
    target: str = JOB


def _run_step(command: str) -> str:
    return CLEAN_JOB.replace("mise run formal:gate -- verify --formal-dir formal", command)


def _l3_sample(name: str, command: str) -> Sample:
    return Sample(name, job=CLEAN_L3_JOB.replace(L3_CALL, command), target=L3_JOB)


def _l3_key(name: str, key: str, before: str = "      - run:") -> Sample:
    """The clean L3 job with `key` added to its run step, or to the line that `before` starts."""
    step = before == "      - run:"
    new = f"      - {key}\n        run:" if step else f"{key}\n{before}"
    return Sample(name, job=CLEAN_L3_JOB.replace(before, new), target=L3_JOB)


SAMPLES: tuple[Sample, ...] = (
    Sample("clean job", clean=True),
    Sample(
        "cache action",
        job=CLEAN_JOB.replace("      - run:", "      - uses: actions/cache@0\n      - run:"),
    ),
    Sample(
        "cache input true",
        action=CLEAN_ACTION.replace("cache: false", "cache: true"),
    ),
    Sample(
        "cache input missing",
        action=CLEAN_ACTION.replace("        cache: false\n", "        install: true\n"),
    ),
    Sample(
        "unlisted action",
        job=CLEAN_JOB.replace("      - run:", "      - uses: moonrepo/setup-rust@0\n      - run:"),
    ),
    Sample("non-ubuntu runner", job=CLEAN_JOB.replace("ubuntu-latest", "self-hosted")),
    Sample(
        "download path escapes runner.temp",
        job=CLEAN_JOB.replace("${{ runner.temp }}/formal-proofs", "formal"),
    ),
    Sample("lake build in a step", job=_run_step("lake build")),
    Sample("cargo in a step", job=_run_step("cargo test")),
    Sample("secret in a step", job=_run_step("echo ${{ secrets.TOKEN }}")),
    Sample("build job output", job=_run_step("echo ${{ needs.formal-build.outputs.x }}")),
    Sample("direct check-gate without verify", job=_run_step("bash check-gate.sh build")),
    Sample("forbidden task formal:diff", job=_run_step("mise run formal:diff")),
    Sample("unresolved task", job=_run_step("mise run formal:nothing")),
    Sample(
        "formal:gate without verify",
        job=_run_step("mise run formal:gate -- build --formal-dir formal"),
    ),
    Sample(
        "depends on formal:build",
        mise=CLEAN_MISE.replace(
            'depends = ["formal:fetch-gate"]', 'depends = ["formal:fetch-gate", "formal:build"]'
        ),
    ),
    Sample(
        "task body with lake build",
        mise=CLEAN_MISE.replace(
            'run = "git fetch origin"', 'run = "git fetch origin && lake build"'
        ),
    ),
    Sample(
        "run entry { task = formal:diff }",
        mise=CLEAN_MISE.replace(
            'run = "bash .local/formal-gate/check-gate.sh"',
            'run = [{ task = "formal:diff" }, "bash .local/formal-gate/check-gate.sh"]',
        ),
    ),
    Sample("mise task shorthand", job=_run_step("mise formal:build")),
    Sample("mise tasks run", job=_run_step("mise tasks run formal:build")),
    Sample("mise shorthand with unresolved task", job=_run_step("mise formal:nothing")),
    Sample(
        "run entry { file } with cargo",
        mise=CLEAN_MISE.replace('run = "git fetch origin"', 'run = [{ file = "x.sh" }]'),
        extra_files=(("x.sh", "cargo test\n"),),
    ),
    Sample(
        "run entry { file } that is missing",
        mise=CLEAN_MISE.replace('run = "git fetch origin"', 'run = [{ file = "x.sh" }]'),
    ),
    Sample("toJSON(secrets)", job=_run_step("echo ${{ toJSON(secrets) }}")),
    Sample("secrets index", job=_run_step("echo ${{ secrets['T'] }}")),
    Sample("github token index", job=_run_step("echo ${{ github['token'] }}")),
    Sample("repository script", job=_run_step("bash scripts/x.sh")),
    Sample("local executable", job=_run_step("./x.sh")),
    Sample("python script", job=_run_step("python3 x.py")),
    Sample("expression-built command", job=_run_step("${{ format('c{0}', 'argo') }} test")),
    Sample("quote-split command", job=_run_step("ca''rgo test")),
    Sample("eval", job=_run_step('eval "$X"')),
    Sample("shell -c", job=_run_step("sh -c 'x'")),
    Sample(
        "root mise.toml defines formal:gate",
        extra_files=(("mise.toml", '[tasks."formal:gate"]\nrun = "lake build"\n'),),
    ),
    Sample(
        "conf.d defines formal:gate",
        extra_files=(
            (".config/mise/conf.d/x.toml", '[tasks."formal:gate"]\nrun = "lake build"\n'),
        ),
    ),
    Sample("mise -C before run", job=_run_step("mise -C . run formal:build")),
    Sample(
        "second gate call on one line",
        job=_run_step("bash check-gate.sh verify && bash check-gate.sh build"),
    ),
    Sample("default-expansion lake", job=_run_step("${LAKE:-lake} build")),
    Sample("absolute lake path", job=_run_step("~/.elan/bin/lake build")),
    Sample(
        "file task calls check-gate without verify",
        job=_run_step("mise run gate-file"),
        extra_files=(
            (
                ".config/mise/tasks/gate-file",
                '#!/usr/bin/env bash\n#MISE depends=["formal:gate"]\nbash check-gate.sh\n',
            ),
        ),
    ),
    Sample(
        "file task depends on formal:build",
        job=_run_step("mise run verify-file"),
        extra_files=(
            (
                ".config/mise/tasks/verify-file",
                '#!/usr/bin/env bash\n#MISE depends=["formal:build"]\ntrue\n',
            ),
        ),
    ),
    Sample("clean L3 job", job=CLEAN_L3_JOB, clean=True, target=L3_JOB),
    _l3_sample("check-axioms.sh build", f"bash {L3_VERIFY_SCRIPT} build --export-out x"),
    _l3_sample("check-axioms.sh without a subcommand", f"bash {L3_VERIFY_SCRIPT}"),
    _l3_sample("second check-axioms.sh call", f"{L3_CALL} && bash {L3_VERIFY_SCRIPT}"),
    _l3_sample("extract.sh in the L3 verify job", f"bash {L3_SCRIPTS}extract.sh"),
    _l3_sample("formal:extract in the L3 verify job", "mise run formal:extract"),
    _l3_sample("L3 build job output", "echo ${{ needs.formal-extract.outputs.x }}"),
    Sample("L3 script in formal-verify", job=_run_step(L3_CALL)),
    _l3_key("L3 step working-directory", "working-directory: dl"),
    _l3_key("L3 step shell", "shell: bash --rcfile dl/x {0}"),
    _l3_key("L3 step BASH_ENV", "env: {BASH_ENV: dl/x}"),
    _l3_key("L3 step continue-on-error", "continue-on-error: true"),
    _l3_key("L3 job BASH_ENV", "    env: {BASH_ENV: dl/x}", "    steps:"),
    _l3_key("L3 job continue-on-error", "    continue-on-error: true", "    steps:"),
    _l3_key("L3 job defaults", "    defaults: {run: {working-directory: dl}}", "    steps:"),
    _l3_key("L3 workflow defaults", "defaults: {run: {shell: sh}}", "jobs:"),
    _l3_sample("L3 leading cd", f"cd dl && {L3_CALL}"),
    _l3_sample("L3 cd after a separator", f"true; pushd dl; {L3_CALL}"),
    Sample(
        "L3 indented cd",
        job=CLEAN_L3_JOB.replace(
            "- run: ", "- run: |\n          true\n            cd dl\n          "
        ),
        target=L3_JOB,
    ),
)


def run_sample(sample: Sample) -> list[str]:
    files = {".config/mise/config.toml": sample.mise, **dict(sample.extra_files)}
    workflow = parse_yaml(sample.job, sample.name)

    def read_action(_: str) -> dict[str, object] | None:
        return parse_yaml(sample.action, sample.name)

    return check_job(workflow, sample.name, RepoFiles(None, files), read_action, sample.target)


def self_check() -> list[str]:
    problems: list[str] = []
    for sample in SAMPLES:
        found = run_sample(sample)
        if sample.clean and found:
            problems.append(f"self-check: clean sample rejected: {found}")
        if not sample.clean and not found:
            problems.append(f"self-check: sample `{sample.name}` was not reported")
    return problems


def check_repository(root: Path) -> list[str]:
    repo_files = RepoFiles(root)

    def read_action(uses: str) -> dict[str, object] | None:
        for name in ("action.yml", "action.yaml"):
            text = repo_files.read(f"{uses.removeprefix('./').rstrip('/')}/{name}")
            if text is not None:
                return parse_yaml(text, uses)
        return None

    violations: list[str] = []
    for workflow_path, job in TARGETS:
        text = repo_files.read(workflow_path)
        if text is None:
            violations.append(f"{workflow_path}: file not found")
            continue
        workflow = parse_yaml(text, workflow_path)
        violations += check_job(workflow, f"{workflow_path}:{job}", repo_files, read_action, job)
    return violations


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n", 1)[0] if __doc__ else None)
    parser.add_argument("--repo-root", type=Path, default=Path.cwd())
    args = parser.parse_args()
    try:
        violations = self_check() + check_repository(cast("Path", args.repo_root))
    except ParseError as err:
        print(f"::error::{err}")
        return 2
    for violation in violations:
        print(f"::error::{violation}")
    if violations:
        return 1
    print(
        f"formal verify isolation holds in {len(TARGETS)} jobs; {len(SAMPLES)} self-check samples behave"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
