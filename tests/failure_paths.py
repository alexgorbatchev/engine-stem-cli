import fcntl
import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import threading
import time


def running(pid):
    status = subprocess.run(
        ["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True
    ).stdout.strip()
    return bool(status) and not status.startswith("Z")


def cancellation(cli, source, root):
    bin_dir = root / "decoder"
    bin_dir.mkdir(exist_ok=True)
    decoder = bin_dir / "ffmpeg"
    decoder.write_text("""#!/usr/bin/env python3
import os
from pathlib import Path
import signal
import subprocess
import sys

Path(next(arg for arg in sys.argv if arg.endswith("/vocals.wav"))).write_bytes(b"partial")
child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
ready = Path(os.environ["STEM_TEST_READY"])
pending = ready.with_suffix(".tmp")
pending.write_text(f"{os.getpid()} {child.pid}")
pending.rename(ready)
signal.pause()
""")
    decoder.chmod(0o755)

    for signum in (signal.SIGINT, signal.SIGTERM):
        name = Path(source).suffix[1:] + "-" + signum.name
        ready = root / (name + ".ready")
        output = root / name
        output.mkdir()
        existing = output / "vocals.wav"
        existing.write_bytes(b"original")
        env = dict(os.environ, PATH=f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
                   AGENT="1", STEM_TEST_READY=str(ready))
        pids = []
        decoder_group = None
        with (root / (name + ".err")).open("w+") as stderr:
            process = subprocess.Popen(
                [cli, "--quiet", "extract", source, output], stdout=subprocess.DEVNULL,
                stderr=stderr, env=env, start_new_session=True,
            )
            try:
                deadline = time.monotonic() + 5
                while not ready.exists():
                    assert process.poll() is None and time.monotonic() < deadline
                    time.sleep(0.02)
                pids = [int(pid) for pid in ready.read_text().split()]
                decoder_group = os.getpgid(pids[0])
                process.send_signal(signum)
                status = process.wait(timeout=3)
                stderr.seek(0)
                diagnostic = stderr.read()
                assert status == 130, (signum.name, status, diagnostic, list(root.glob(".*engine-stem-cli-*")))
                assert diagnostic == "ERR: extraction cancelled\n", diagnostic
                assert existing.read_bytes() == b"original"
                assert list(output.iterdir()) == [existing]
                assert not list(root.glob(".*engine-stem-cli-*"))
                assert not list((root / "temporary").iterdir())
                assert not any(running(pid) for pid in pids), (signum.name, pids)
            finally:
                for group in {process.pid, decoder_group} - {None}:
                    try:
                        os.killpg(group, signal.SIGTERM)
                    except ProcessLookupError:
                        pass
                deadline = time.monotonic() + 1
                while time.monotonic() < deadline and (
                    process.poll() is None or any(running(pid) for pid in pids)
                ):
                    time.sleep(0.02)
                if process.poll() is None or any(running(pid) for pid in pids):
                    for group in {process.pid, decoder_group} - {None}:
                        try:
                            os.killpg(group, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                process.wait(timeout=2)


def conversion_cancellation(cli, source, root):
    """A FIFO stands in for the Engine DJ binary, so the signal always lands during conversion."""
    existing = root / "kept.m4a"
    existing.write_bytes(b"original")
    output = root / "unwritten"
    engine = (root / "engine").read_bytes()
    for arguments, message in ((["decrypt", source, existing, "--force"], "conversion cancelled"),
                               (["encrypt", source, existing, "--force"], "conversion cancelled"),
                               (["extract", source, output], "extraction cancelled")):
        for signum in (signal.SIGINT, signal.SIGTERM):
            fifo = root / f"{arguments[0]}-{signum.name}.fifo"
            os.mkfifo(fifo)
            with subprocess.Popen(
                [cli, "--verbose", *arguments], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                text=True, env=dict(os.environ, AGENT="1", ENGINE_DJ_APP_PATH=str(fifo)),
                start_new_session=True,
            ) as process:
                watchdog = threading.Timer(10, process.kill)
                watchdog.start()
                try:
                    # A write-only open succeeds once the CLI is reading.
                    deadline = time.monotonic() + 5
                    while True:
                        try:
                            writer = os.open(fifo, os.O_WRONLY | os.O_NONBLOCK)
                            break
                        except OSError:
                            assert process.poll() is None and time.monotonic() < deadline
                            time.sleep(0.02)
                    os.set_blocking(writer, True)
                    with os.fdopen(writer, "wb") as pipe:
                        process.send_signal(signum)
                        time.sleep(0.05)
                        assert process.poll() is None
                        pipe.write(engine)
                    stdout, stderr = process.communicate(timeout=5)
                    assert (process.returncode, stderr) == (130, f"ERR: {message}\n")
                    # The work stops before the next sample instead of running to completion.
                    assert "PKCS#7" not in stdout and "OK:" not in stdout, stdout
                finally:
                    watchdog.cancel()
                    if process.poll() is None:
                        process.kill()
                        process.wait(timeout=2)
            assert existing.read_bytes() == b"original"
            assert not output.exists()
            assert not list(root.glob(".*blood-tmp*"))
            assert not list((root / "temporary").iterdir())


def publication_lock(cli, source, root):
    output = root / "waiting-output"
    directory = os.open(root, os.O_RDONLY)
    try:
        fcntl.flock(directory, fcntl.LOCK_EX)
        with subprocess.Popen(
            [cli, "--quiet", "extract", source, output],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
            env=dict(os.environ, AGENT="1"), start_new_session=True,
        ) as process:
            try:
                deadline = time.monotonic() + 5
                while not list(root.glob(".*engine-stem-cli-*/other.wav")):
                    assert process.poll() is None and time.monotonic() < deadline
                    time.sleep(0.02)
                time.sleep(0.15)
                assert process.poll() is None
                process.send_signal(signal.SIGTERM)
                stdout, stderr = process.communicate(timeout=3)
                assert (process.returncode, stdout, stderr) == (130, "", "ERR: extraction cancelled\n")
                assert not output.exists()
                assert not list(root.glob(".*engine-stem-cli-*"))
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=2)
    finally:
        os.close(directory)


def publication(cli, source, root):
    if not hasattr(os, "chflags"):
        return

    output = root / "locked-output"
    output.mkdir()
    existing = {"vocals.wav": b"original vocals", "bass.wav": b"original bass",
                "other.wav": b"original other", "notes.txt": b"unrelated"}
    for name, contents in existing.items():
        (output / name).write_bytes(contents)
    locked = output / "bass.wav"
    os.chflags(locked, stat.UF_IMMUTABLE)  # UF_IMMUTABLE makes a late rename fail on macOS.
    try:
        result = subprocess.run([cli, "--quiet", "extract", source, output],
                                capture_output=True, timeout=5)
        assert result.returncode == 1, result
        assert {file.name: file.read_bytes() for file in output.iterdir()} == existing
        assert not list(root.glob(".*engine-stem-cli-*"))
    finally:
        os.chflags(locked, 0)


if __name__ == "__main__":
    cli, source, encrypted, directory = sys.argv[1:]
    root = Path(directory)
    cancellation(cli, source, root)
    cancellation(cli, encrypted, root)
    conversion_cancellation(cli, encrypted, root)
    publication_lock(cli, source, root)
    publication(cli, source, root)
