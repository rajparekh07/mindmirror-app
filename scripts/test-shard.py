#!/usr/bin/env python3
"""Run one share of the workspace's tests, so several machines can split them.

Usage: scripts/test-shard.py 2/4      the second of four shares
       scripts/test-shard.py 1/1      every test, as `cargo test --workspace` runs them

It builds what `cargo test --workspace --locked` builds, lists every test in every test binary and
runs each test whose place in that list falls to this share. The list is the same on every machine,
so shares 1/4 to 4/4 together run each test exactly once. A test keeps running beside others from
its own binary, as with `cargo test`. The first share also runs the doc tests and the test binaries
that are their own runner (`harness = false`), which can't be split.

It fails when a test fails, when a binary runs another number of tests than it was given, or when
there are no tests to run.
"""

import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")


def say(text):
    print(f"test-shard: {text}", flush=True)


def fail(text):
    sys.exit(f"test-shard: {text}")


def share(arg):
    """`2/4` as (2, 4)."""
    found = re.fullmatch(r"([1-9]\d*)/([1-9]\d*)", arg)
    if not found or int(found[1]) > int(found[2]):
        fail(f"'{arg}' is not a share such as 2/4")
    return int(found[1]), int(found[2])


def test_binaries():
    """Build the tests. Returns (name, program, crate folder, is its own runner) for each binary."""
    cargo = ["cargo", "test", "--workspace", "--locked", "--no-run"]
    built = subprocess.run(
        [*cargo, "--message-format=json-render-diagnostics"], cwd=ROOT, stdout=subprocess.PIPE
    )
    if built.returncode != 0:
        fail("the tests don't build")
    binaries = []
    for line in built.stdout.splitlines():
        made = json.loads(line)
        if made.get("reason") != "compiler-artifact" or not made.get("executable"):
            continue
        if not made["profile"]["test"]:
            continue
        crate = Path(made["manifest_path"]).parent
        kind, name = made["target"]["kind"][0], made["target"]["name"]
        manifest = tomllib.loads((crate / "Cargo.toml").read_text())
        own_runner = kind == "test" and any(
            t.get("name") == name and t.get("harness") is False for t in manifest.get("test", [])
        )
        binaries.append((f"{crate.name} {kind} {name}", made["executable"], crate, own_runner))
    return sorted(binaries)


def environment(crate):
    """What `cargo test` tells a test about where it is."""
    return {**os.environ, "CARGO_MANIFEST_DIR": str(crate)}


def tests_in(program, crate):
    """The names of a binary's tests, ignored ones included."""
    listed = subprocess.run(
        [program, "--list", "--format", "terse"],
        cwd=crate,
        env=environment(crate),
        stdout=subprocess.PIPE,
        text=True,
    )
    if listed.returncode != 0:
        fail(f"{program} can't list its tests")
    return sorted(n[: -len(": test")] for n in listed.stdout.splitlines() if n.endswith(": test"))


def run(name, program, crate, tests):
    """Run these tests of a binary. Returns what went wrong, or None."""
    say(f"{name}: {len(tests)} tests")
    # Only the names, so no filter can match more: --exact takes each as a whole name.
    running = subprocess.Popen(
        [program, "--exact", *tests],
        cwd=crate,
        env=environment(crate),
        stdout=subprocess.PIPE,
        text=True,
        errors="replace",
    )
    ran = None
    for line in running.stdout:
        print(line, end="", flush=True)
        if found := RESULT.match(line):
            ran = sum(int(n) for n in found.groups())
    if running.wait() != 0:
        return f"{name} failed"
    if ran != len(tests):
        return f"{name} ran {ran} tests, not the {len(tests)} it was given"
    return None


def main():
    if len(sys.argv) != 2:
        fail("say which share to run, such as 2/4")
    mine, shares = share(sys.argv[1])
    place = given = total = 0
    wrong = []
    for name, program, crate, own_runner in test_binaries():
        if own_runner:
            if mine == 1:
                say(f"{name}: all of it")
                if subprocess.run([program], cwd=crate, env=environment(crate)).returncode != 0:
                    wrong.append(f"{name} failed")
            continue
        take = []
        for test in tests_in(program, crate):
            if place % shares == mine - 1:
                take.append(test)
            place += 1
        given += len(take)
        if take and (went_wrong := run(name, program, crate, take)):
            wrong.append(went_wrong)
    total = place
    if mine == 1:
        say("doc tests")
        doc = ["cargo", "test", "--workspace", "--locked", "--doc"]
        if subprocess.run(doc, cwd=ROOT).returncode != 0:
            wrong.append("the doc tests failed")
    if given == 0:
        wrong.append("there were no tests to run")
    if wrong:
        fail("; ".join(wrong))
    say(f"ok, share {mine} of {shares}: {given} of {total} tests")


if __name__ == "__main__":
    main()
