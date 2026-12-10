"""Exercise the documented ad hoc bundler and temporary-root installer only."""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time


REPO = Path(os.environ["ACCEPTANCE_REPO"])
ROOT = Path(os.environ["TEST_TMP"])
CONFIG = Path(os.environ["RUNDEV_HOME"])
CONTRACT = {"protocol": {"major": 1, "minor": 0}, "test_contract": 1}
children = []
daemons = set()


def command(argv, timeout=10, env=None):
    child = subprocess.Popen([str(arg) for arg in argv], cwd=REPO, env=env,
                             stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE, start_new_session=True)
    children.append(child)
    try:
        # clock-wait: bounded completion of a build, installer, or probe; no state-setting sleeps.
        out, err = child.communicate(timeout=timeout)
        assert child.returncode == 0, f"{argv}: exit {child.returncode}\n{out.decode()}\n{err.decode()}"
        return out.decode()
    finally:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        child.wait()


def bundle(label, version=None):
    output = ROOT / label
    output.mkdir()
    args = ["/bin/bash", REPO / "scripts/bundle.sh", "--adhoc", "--out", output]
    if version:
        args += ["--version", version]
    # clock-wait: two real packaging builds are the acceptance assertion; 300 s bounds each build.
    env = dict(os.environ)
    # Toolchain homes stay real, while app data and compiler caches remain disposable.
    env["PATH"] = str(Path(env["CARGO_HOME"]) / "bin") + ":/usr/bin:/bin"
    env["CLANG_MODULE_CACHE_PATH"] = str(ROOT / "clang-cache")
    env["SWIFTPM_MODULECACHE_OVERRIDE"] = str(ROOT / "swift-cache")
    printed = command(args, timeout=300, env=env)
    archives = list(output.glob("RunDev-*.zip"))
    assert len(archives) == 1, f"expected one ad hoc ZIP in {output}: {archives}"
    archive = archives[0]
    assert archive.stat().st_size > 0 and str(archive) in printed.splitlines(), printed
    if version:
        assert archive.name == f"RunDev-{version}.zip", archive
    return archive


def probe_binary():
    path = Path(os.environ.get("RUNDEV_PROBE_BIN", "target/debug/rundev-probe"))
    if not path.is_absolute():
        path = REPO / path
    assert path.is_file(), f"rundev-probe not built: {path}"
    return path


def hello():
    value = json.loads(command([probe_binary(), "hello"]))
    assert value["type"] == "hello", value
    assert isinstance(value["pid"], int) and value["pid"] > 1, value
    daemons.add(value["pid"])
    return value


def wait_socket():
    # clock-wait: wait for the installer-started daemon's private socket, with a failure deadline.
    deadline = time.monotonic() + 10
    while not (CONFIG / "rundev.sock").exists():
        assert time.monotonic() < deadline, "installer did not start daemon"
        time.sleep(0.01)


def contents(app):
    result = {}
    for path in sorted(app.rglob("*")):
        relative = str(path.relative_to(app))
        if path.is_symlink():
            result[relative] = ("symlink", os.readlink(path))
        elif path.is_file():
            result[relative] = ("file", path.read_bytes(), path.stat().st_mode & 0o777)
    assert result, f"empty app bundle: {app}"
    return result


def extract(archive, label):
    destination = ROOT / label
    destination.mkdir()
    command(["/usr/bin/ditto", "-x", "-k", archive, destination])
    app = destination / "RunDev.app"
    assert (app / "Contents/Resources/install.sh").is_file(), "bundled installer missing"
    binary = app / "Contents/Resources/rundev"
    assert json.loads(command([binary, "contract"])) == CONTRACT, "unsafe bundled rundev"
    return app


def update():
    old_version, new_version = "0.4.0", "0.4.1"
    old_zip = bundle("old-build", old_version)
    new_zip = bundle("new-build", new_version)
    old_app = extract(old_zip, "old-extracted")
    new_app = extract(new_zip, "new-extracted")
    install_root = ROOT / "installed"
    install_root.mkdir()
    command(["/bin/bash", old_app / "Contents/Resources/install.sh",
             "--root", install_root, "--zip", old_zip])
    wait_socket()
    before = hello()
    assert before["version"] == old_version, before
    installed = install_root / "RunDev.app"
    assert contents(installed) == contents(old_app), "initial app is not the previous build"
    # Invoke the installed previous build's updater, not the new archive's installer.
    command(["/bin/bash", installed / "Contents/Resources/install.sh",
             "--root", install_root, "--zip", new_zip])
    wait_socket()
    after = hello()
    assert after["version"] == new_version, after
    assert after["pid"] != before["pid"], "daemon was not replaced"
    assert contents(installed) == contents(new_app), "installed app differs from the new build"
    try:
        os.kill(before["pid"], 0)
    except ProcessLookupError:
        pass
    else:
        raise AssertionError("previous daemon is still alive after update")
    env = dict(os.environ, RUNDEV_APP_PATH_OVERRIDE=str(installed))
    about = json.loads(command([installed / "Contents/MacOS/RunDev", "--about-json"], env=env))
    assert about["version"] == new_version, about


def cleanup():
    # Also find a detached installer child that failed before opening its socket.
    executable = str(ROOT / "installed/RunDev.app/Contents/Resources/rundev")
    try:
        listing = subprocess.run(["/bin/ps", "-axo", "pid=,command="], capture_output=True,
                                 text=True, timeout=1, check=True).stdout
        for line in listing.splitlines():
            fields = line.strip().split(None, 1)
            if len(fields) == 2 and fields[1] == executable + " daemon":
                daemons.add(int(fields[0]))
    except (OSError, ValueError, subprocess.SubprocessError):
        pass
    # An installer can fail after detaching its daemon. Discover that child through the private
    # socket even if no normal probe completed; never read the owner's state or signal owner PIDs.
    try:
        with socket.socket(socket.AF_UNIX) as peer:
            peer.settimeout(0.5)
            peer.connect(str(CONFIG / "rundev.sock"))
            peer.sendall((json.dumps({"type": "hello", "protocol": {"major": 1, "minor": 0},
                                     "client": "probe", "version": "0.4.0", "pid": os.getpid()}) + "\n").encode())
            with peer.makefile("rb") as stream:
                value = json.loads(stream.readline())
            if value.get("type") == "hello" and isinstance(value.get("pid"), int) and value["pid"] > 1:
                daemons.add(value["pid"])
    except (OSError, ValueError):
        pass
    for pid in daemons:
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    for child in children:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        child.wait()
    for pid in daemons:
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


def main():
    def interrupted(signum, frame):
        raise SystemExit(128 + signum)
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    try:
        if sys.argv[1] == "reproducible":
            commit = command(["/usr/bin/git", "rev-parse", "HEAD"]).strip()
            first = bundle("first-build")
            assert command(["/usr/bin/git", "rev-parse", "HEAD"]).strip() == commit
            second = bundle("second-build")
            assert command(["/usr/bin/git", "rev-parse", "HEAD"]).strip() == commit
            assert first.read_bytes() == second.read_bytes(), "same-commit ad hoc ZIPs differ"
        elif sys.argv[1] == "update":
            update()
        else:
            raise AssertionError("unknown packaging check")
    finally:
        cleanup()


if __name__ == "__main__":
    main()
