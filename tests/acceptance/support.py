"""Black-box process and artifact checks for the shell acceptance targets."""
import json
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import sys
import time


def run(argv, timeout=10):
    process = subprocess.Popen(argv, start_new_session=True, stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    def interrupted(signum, frame):
        raise SystemExit(128 + signum)
    previous = signal.signal(signal.SIGTERM, interrupted)
    try:
        # clock-wait: bounded process completion, not a sleep to manufacture a state transition.
        out, err = process.communicate(timeout=timeout)
        sys.stdout.buffer.write(out)
        sys.stderr.buffer.write(err)
        return process.returncode
    finally:
        try:
            os.killpg(process.pid, signal.SIGTERM)
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        process.wait(timeout=0.5)
        signal.signal(signal.SIGTERM, previous)


def peer(transcript):
    os.setsid()
    path = Path(os.environ["RUNDEV_HOME"]) / "rundev.sock"
    server = socket.socket(socket.AF_UNIX)
    server.bind(str(path))
    server.listen(1)
    # clock-wait: bounded socket I/O while the tested client connects and closes.
    server.settimeout(9)
    conn, _ = server.accept()
    conn.settimeout(2)
    stream = conn.makefile("rb")
    hello = json.loads(stream.readline())
    assert hello["type"] == "hello", hello
    major = hello["protocol"]["major"]
    conn.sendall((json.dumps({"type": "hello", "protocol": {"major": major + 1, "minor": 0},
                              "pid": os.getpid(), "version": "99.0.0"}) + "\n").encode())
    remaining = stream.read()
    Path(transcript).write_text(json.dumps({"hello": hello, "after_hello": remaining.decode()}))
    conn.close()
    server.close()


def wait_file(path):
    deadline = time.monotonic() + 10
    while not Path(path).exists():
        assert time.monotonic() < deadline, "file did not appear: " + path
        time.sleep(0.01)


def target_dependency(description, macos):
    package = json.loads(Path(description).read_text())
    targets = {target["name"]: target for target in package["targets"]}
    assert "RunDev" in targets, "macos package has no RunDev target"
    assert "MacKit" in targets["RunDev"].get("product_dependencies", []), (
        "RunDev target does not use product MacKit")
    macos = Path(macos).resolve()
    dependencies = [dependency for dependency in package.get("dependencies", [])
                    if dependency.get("identity") == "mac-kit"]
    assert len(dependencies) == 1, "macos package must have one mac-kit dependency"
    dependency = dependencies[0]
    assert dependency.get("type") == "fileSystem", "mac-kit must be a local dependency"
    assert dependency.get("path"), "mac-kit dependency has no path"
    assert (macos / dependency["path"]).resolve() == (macos / "Vendor/mac-kit").resolve(), (
        "mac-kit dependency must use macos/Vendor/mac-kit")


def doc_parity(repo, help_file, version_file):
    repo = Path(repo)
    help_text = Path(help_file).read_text()
    block = re.search(r"(?ms)^Commands:\s*\n(.*?)(?=^\S|\Z)", help_text)
    assert block, "rundev --help has no Commands section"
    commands = set(re.findall(r"^\s{2,}([a-z][a-z0-9-]*)\s", block[1], re.M)) - {"help"}
    assert commands, "empty command list"
    version = re.search(r"\b\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?\b", Path(version_file).read_text())
    assert version, "rundev --version has no version"
    paths = ["README.md", "src/docs/ARCHITECTURE.md", "llms.txt", "SKILL.md", "rundev/SKILL.md"]
    if (repo / "SPEC.md").exists():
        paths.append("SPEC.md")
    for path in paths:
        text = (repo / path).read_text()
        assert version[0] in text, f"{path} does not state version {version[0]}"
        # A command listing uses the binary name, not merely an English word such as 'list'.
        listed = set(re.findall(r"\b(?:rundev|run\.dev)\s+([a-z][a-z0-9-]*)", text))
        assert commands <= listed, f"{path} missing commands: {sorted(commands - listed)}"
        # Help/contract test seams need not be described as product commands.
        extras = listed - commands - {"help"}
        assert not extras, f"{path} lists non-help commands: {sorted(extras)}"


def guards(kit):
    kit = Path(kit)
    fixtures = sorted((kit / "Tests/Fixtures/Guards").glob("*/bad"))
    assert fixtures, "kit has no adversarial guard fixtures"
    for bad in fixtures:
        rule = bad.parent.name
        good = bad.parent / "good"
        assert bad.is_dir() and good.is_dir(), f"missing bad/good pair for {rule}"
        for folder, expected in [(bad, 1), (good, 0)]:
            log = Path(os.environ["TEST_TMP"]) / f"guard-{rule}-{folder.name}.log"
            with log.open("wb") as output:
                process = subprocess.Popen(["/bin/bash", str(kit / "scripts/guard.sh"), str(folder)],
                                           stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
                try:
                    # clock-wait: bounded completion of the real guard command for one fixture folder.
                    status = process.wait(timeout=10)
                finally:
                    try:
                        os.killpg(process.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    process.wait()
            text = log.read_text()
            assert status == expected, f"{folder}: exit {status}, expected {expected}\n{text}"
            violations = re.findall(r"^guard: (.+):([1-9][0-9]*): (\S+)\s*$", text, re.M)
            if expected:
                assert violations, f"{folder}: missing guard diagnostic\n{text}"
                assert any(found_rule == rule for _, _, found_rule in violations), (rule, violations)
                diagnostics = [line for line in text.splitlines() if line.startswith("guard:")]
                assert len(diagnostics) == len(violations), f"malformed guard diagnostic: {text}"
            else:
                assert not violations, f"clean fixture reported violations: {text}"


def findings(actual, baseline):
    def pairs(path):
        values = json.loads(Path(path).read_text())
        assert isinstance(values, list), "detector output must be a JSON array"
        result = set()
        for value in values:
            assert isinstance(value, dict), value
            assert isinstance(value.get("antipattern"), str) and isinstance(value.get("snippet"), str), value
            result.add((value["antipattern"], value["snippet"]))
        return result
    new = pairs(actual) - pairs(baseline)
    assert not new, f"new homepage findings: {sorted(new)}"


def main():
    command, *args = sys.argv[1:]
    if command == "run":
        return run(args)
    if command == "run-build":
        # clock-wait: U7 requires a full macos package build; this is not a protocol polling budget.
        return run(args, timeout=300)
    if command == "contract":
        actual = json.loads(Path(args[0]).read_text())
        expected = {"protocol": {"major": 1, "minor": 0}, "test_contract": 1}
        assert json.dumps(actual, sort_keys=True) == json.dumps(expected, sort_keys=True)
    elif command == "peer":
        peer(*args)
    elif command == "wait-file":
        wait_file(*args)
    elif command == "peer-result":
        data = json.loads(Path(args[0]).read_text())
        assert data["hello"]["type"] == "hello"
        assert data["after_hello"] == "", "old client sent bytes after incompatible daemon hello"
    elif command == "target-dependency":
        target_dependency(*args)
    elif command == "doc-parity":
        doc_parity(*args)
    elif command == "guards":
        guards(*args)
    elif command == "findings":
        findings(*args)
    elif command == "detector":
        candidates = [p for p in (Path(args[0]) / ".impeccable/bin").glob("*/impeccable")
                      if p.is_file() and os.access(p, os.X_OK)]
        assert candidates, "impeccable not built"
        def version(path):
            return [int(n) for n in re.findall(r"\d+", path.parent.name)]
        print(max(candidates, key=version))
    else:
        raise AssertionError("unknown support operation: " + command)
    return 0


if __name__ == "__main__":
    sys.exit(main())
