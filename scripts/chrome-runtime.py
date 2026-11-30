# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
# ─── How to run ───
# python3 /scripts/chrome-runtime.py

from __future__ import annotations

import os
import signal
import socket
import socketserver
import subprocess
import sys
import threading
import time
import traceback
from collections.abc import Callable
from pathlib import Path
from types import FrameType
from typing import ClassVar, Final

HEADER_LIMIT, HEADER_TIMEOUT_SECS = 65_536, 2.0
UPSTREAM_CONNECT_TIMEOUT_SECS, BROWSER_STOP_TIMEOUT_SECS = 10.0, 5.0
BROWSER_STARTUP_TIMEOUT_SECS: Final = 25.0
UPSTREAM_PROBE_TIMEOUT_SECS, PROCESS_POLL_SECS, PROCESS_WAIT_SECS = 0.2, 0.1, 1.0
STARTUP_FAILURE_COOLDOWN_SECS: Final = 5.0
HEALTH_RESPONSE: Final = b"HTTP/1.1 200 OK\r\nContent-Length:2\r\n\r\nOK"
UNHEALTHY_RESPONSE: Final = (
    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length:6\r\n\r\nVIEWER"
)
VIEWER_STARTUP_TIMEOUT_SECS: Final = 10.0


class BrowserLifecycle:
    def __init__(
        self,
        start: Callable[[], None],
        stop: Callable[[], None],
        idle_timeout: float,
    ) -> None:
        self._start = start
        self._stop = stop
        self._idle_timeout = idle_timeout
        self._condition = threading.Condition()
        self._active_leases = 0
        self._running = False
        self._idle_since = time.monotonic()
        self._closing = False
        self._starting = False
        self._start_failure: tuple[float, OSError] | None = None
        self._monitor = threading.Thread(target=self._monitor_idle, daemon=True)
        self._monitor.start()

    def acquire(self) -> None:
        with self._condition:
            self._active_leases += 1
            try:
                self._start_shared()
            except OSError:
                self._active_leases -= 1
                self._running = False
                raise
            self._running = True

    def _start_shared(self) -> None:
        # Single-flight startup with failure cooldown. Without this, every
        # queued relay request runs the full startup serially after a
        # failure, and a request flood during an outage turns into a
        # restart storm that delays recovery.
        while self._starting:
            self._condition.wait()
        failure = self._start_failure
        if failure is not None:
            failed_at, error = failure
            if time.monotonic() - failed_at < STARTUP_FAILURE_COOLDOWN_SECS:
                raise error
            self._start_failure = None
        self._starting = True
        try:
            self._start()
        except OSError as error:
            self._start_failure = (time.monotonic(), error)
            raise
        finally:
            self._starting = False
            self._condition.notify_all()

    def release(self) -> None:
        with self._condition:
            self._active_leases -= 1
            if self._active_leases == 0:
                self._idle_since = time.monotonic()
                self._condition.notify_all()

    def close(self) -> None:
        with self._condition:
            self._closing = True
            self._condition.notify_all()
        self._monitor.join()
        with self._condition:
            if self._running:
                self._stop()
                self._running = False

    def _monitor_idle(self) -> None:
        with self._condition:
            while not self._closing:
                if self._running and self._active_leases == 0:
                    remaining = self._idle_timeout - (
                        time.monotonic() - self._idle_since
                    )
                    if remaining <= 0:
                        self._stop()
                        self._running = False
                        continue
                    self._condition.wait(timeout=remaining)
                    continue
                self._condition.wait()


def relay_sockets(client: socket.socket, upstream: socket.socket) -> None:
    client.settimeout(None)
    upstream.settimeout(None)

    def pump(source: socket.socket, destination: socket.socket) -> None:
        try:
            while chunk := source.recv(65_536):
                destination.sendall(chunk)
        except OSError:
            return
        finally:
            for peer in (source, destination):
                try:
                    peer.shutdown(socket.SHUT_RDWR)
                except OSError:
                    continue

    threads = (
        threading.Thread(target=pump, args=(client, upstream), daemon=True),
        threading.Thread(target=pump, args=(upstream, client), daemon=True),
    )
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


class DemandRelayHandler(socketserver.BaseRequestHandler):
    lifecycle: ClassVar[BrowserLifecycle]
    upstream_address: ClassVar[tuple[str, int]]
    healthy: ClassVar[Callable[[], bool]]

    def handle(self) -> None:
        request = self._read_request()
        if request is None:
            return
        if request.split(b" ", 2)[:2] == [b"GET", b"/healthz"]:
            healthy = type(self).healthy()
            self.request.sendall(HEALTH_RESPONSE if healthy else UNHEALTHY_RESPONSE)
            return
        try:
            self.lifecycle.acquire()
        except OSError:
            return
        try:
            upstream = socket.create_connection(
                self.upstream_address,
                timeout=UPSTREAM_CONNECT_TIMEOUT_SECS,
            )
            with upstream:
                upstream.settimeout(None)
                upstream.sendall(request)
                relay_sockets(self.request, upstream)
        except OSError:
            return
        finally:
            self.lifecycle.release()

    def _read_request(self) -> bytes | None:
        self.request.settimeout(HEADER_TIMEOUT_SECS)
        chunks = bytearray()
        try:
            while b"\r\n\r\n" not in chunks:
                chunk = self.request.recv(min(4096, HEADER_LIMIT - len(chunks)))
                if not chunk:
                    return None
                chunks.extend(chunk)
                if len(chunks) == HEADER_LIMIT and b"\r\n\r\n" not in chunks:
                    return None
        except (OSError, TimeoutError):
            return None
        return bytes(chunks)


class DemandRelayServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(
        self,
        address: tuple[str, int],
        lifecycle: BrowserLifecycle,
        upstream_address: tuple[str, int],
        healthy: Callable[[], bool] = lambda: True,
    ) -> None:
        handler_type = type(
            "ScopedDemandRelayHandler",
            (DemandRelayHandler,),
            {
                "lifecycle": lifecycle,
                "upstream_address": upstream_address,
                "healthy": staticmethod(healthy),
            },
        )
        super().__init__(address, handler_type)


class BrowserProcess:
    """Xvfb + Chromium started by scripts/browser-session.sh as one tree."""

    def __init__(
        self,
        user_uid: int,
        user: str = "imauth",
        profile_dir: str = "/home/imauth/.config/chromium",
        startup_timeout: float = BROWSER_STARTUP_TIMEOUT_SECS,
    ) -> None:
        self._user_uid = user_uid
        self._user = user
        self._profile_dir = Path(profile_dir)
        self._startup_timeout = startup_timeout
        self._process: subprocess.Popen[bytes] | None = None
        self._known_pids: list[tuple[int, int]] = []

    def start(self) -> None:
        if self._cdp_ready():
            if self._process is None or self._process.poll() is not None:
                # Adopting a browser whose supervisor is gone: rebuild
                # ownership or a later stop() finds nothing to signal. The
                # container runs only the browser as the browser user, so a
                # UID scan is exact here.
                self._adopt_owned_pids()
            return
        if self._owned_pids():
            self.stop()
        for lock_path in self._profile_dir.glob("Singleton*"):
            try:
                lock_path.unlink()
            except FileNotFoundError:
                continue
        self._process = subprocess.Popen(
            ["runuser", "-u", self._user, "--", "/scripts/browser-session.sh"]
        )
        deadline = time.monotonic() + self._startup_timeout
        while time.monotonic() < deadline:
            if self._process.poll() is not None:
                self.stop()
                raise OSError("browser startup exited before CDP became ready")
            if self._cdp_ready():
                self._known_pids = self._recorded_owned_pids()
                return
            time.sleep(PROCESS_POLL_SECS)
        self.stop()
        raise OSError("browser CDP did not become ready before timeout")

    def _cdp_ready(self) -> bool:
        # Require a real CDP identity, not just an open TCP port — anything
        # adopted as the browser receives authentication and cookie traffic.
        try:
            with socket.create_connection(
                ("127.0.0.1", 9222), timeout=UPSTREAM_PROBE_TIMEOUT_SECS
            ) as probe:
                probe.sendall(
                    b"GET /json/version HTTP/1.1\r\n"
                    b"Host: 127.0.0.1:9222\r\n"
                    b"Connection: close\r\n\r\n"
                )
                return b'"Browser"' in probe.recv(4096)
        except OSError:
            return False

    def stop(self) -> None:
        if self._process is not None and self._process.poll() is None:
            self._process.terminate()
        self._signal_owned(signal.SIGTERM)
        deadline = time.monotonic() + BROWSER_STOP_TIMEOUT_SECS
        while self._owned_pids() and time.monotonic() < deadline:
            time.sleep(PROCESS_POLL_SECS)
        self._signal_owned(signal.SIGKILL)
        if self._process is not None:
            try:
                self._process.wait(timeout=PROCESS_WAIT_SECS)
            except subprocess.TimeoutExpired:
                self._process.kill()
                self._process.wait()
        self._process = None
        self._known_pids = []

    def _signal_owned(self, signal_number: signal.Signals) -> None:
        for pid in self._owned_pids():
            try:
                os.kill(pid, signal_number)
            except ProcessLookupError:
                continue

    def _proc_start_time(self, pid: int) -> int | None:
        try:
            stat = Path(f"/proc/{pid}/stat").read_text()
            return int(stat[stat.rindex(")") + 2 :].split()[19])
        except (OSError, ValueError, IndexError):
            return None

    def _adopt_owned_pids(self) -> None:
        adopted: list[tuple[int, int]] = []
        for status_path in Path("/proc").glob("[0-9]*/status"):
            try:
                if status_path.parent.stat().st_uid != self._user_uid:
                    continue
                status_lines = status_path.read_text().splitlines()
                state_line = next(
                    line for line in status_lines if line.startswith("State:")
                )
            except (OSError, StopIteration):
                continue
            if "Z" in state_line.split()[1]:
                continue
            pid = int(status_path.parent.name)
            start_time = self._proc_start_time(pid)
            if start_time is not None:
                adopted.append((pid, start_time))
        self._known_pids = adopted

    def _recorded_owned_pids(self) -> list[tuple[int, int]]:
        recorded: list[tuple[int, int]] = []
        for pid in self._owned_pids():
            start_time = self._proc_start_time(pid)
            if start_time is not None:
                recorded.append((pid, start_time))
        return recorded

    def _owned_pids(self) -> list[int]:
        # Signal only the browser's process tree. Recorded roots are matched
        # on their /proc start time so a PID reused by an unrelated process
        # is never signalled; reparented children stay reachable through the
        # recorded set after a supervisor death.
        roots: set[int] = set()
        for pid, start_time in self._known_pids:
            if self._proc_start_time(pid) == start_time:
                roots.add(pid)
        if self._process is not None and self._process.poll() is None:
            roots.add(self._process.pid)
        if not roots:
            return []
        ppid_of: dict[int, int] = {}
        alive: set[int] = set()
        for status_path in Path("/proc").glob("[0-9]*/status"):
            try:
                status_lines = status_path.read_text().splitlines()
                state_line = next(
                    line for line in status_lines if line.startswith("State:")
                )
                ppid_line = next(
                    line for line in status_lines if line.startswith("PPid:")
                )
            except (OSError, StopIteration):
                continue
            if "Z" in state_line.split()[1]:
                continue
            pid = int(status_path.parent.name)
            alive.add(pid)
            ppid_of[pid] = int(ppid_line.split()[1])
        owned: list[int] = []
        for pid in alive:
            current = pid
            while True:
                if current in roots:
                    owned.append(pid)
                    break
                parent = ppid_of.get(current, 0)
                if parent <= 1 or parent == current:
                    break
                current = parent
        return owned


def start_viewer(bind_address: str) -> threading.Thread:
    """Start the viewer server and wait until it listens.

    The viewer only reads the browser that a login already started; it never
    takes a lease, so an open viewer tab cannot keep the browser alive. If the
    viewer stops, the supervisor shuts down so the container restarts instead
    of staying "healthy" without a login screen.
    """
    import importlib.util

    viewer_path = Path(__file__).with_name("chrome_viewer.py")
    spec = importlib.util.spec_from_file_location("chrome_viewer", viewer_path)
    if spec is None or spec.loader is None:
        raise OSError(f"viewer module missing: {viewer_path}")
    viewer = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(viewer)
    port = int(os.environ.get("VIEWER_PORT", "6901"))
    allowed = viewer.parse_allowed_origins(os.environ.get("VIEWER_ALLOWED_ORIGINS"))
    ready = threading.Event()

    def run() -> None:
        try:
            viewer.serve_forever(
                bind_address, port, ("127.0.0.1", 9222), allowed, ready.set
            )
        except Exception:  # noqa: BLE001 - any viewer failure must stop the container
            traceback.print_exc()
        finally:
            print("viewer stopped; shutting down", file=sys.stderr, flush=True)
            os.kill(os.getpid(), signal.SIGTERM)

    thread = threading.Thread(target=run, name="viewer", daemon=True)
    thread.start()
    if not ready.wait(VIEWER_STARTUP_TIMEOUT_SECS):
        raise OSError(f"viewer did not listen on {bind_address}:{port}")
    return thread


def reap_children(_signum: int, _frame: FrameType | None) -> None:
    try:
        while os.waitpid(-1, os.WNOHANG)[0] != 0:
            pass
    except ChildProcessError:
        return


def main() -> None:
    idle_timeout = float(os.environ.get("IMAUTH_BROWSER_IDLE_TIMEOUT_SECS", "60"))
    bind_address = os.environ.get("CDP_RELAY_BIND_ADDR") or socket.gethostbyname(
        socket.gethostname()
    )
    browser = BrowserProcess(
        user_uid=int(os.environ.get("BROWSER_USER_UID", "1000")),
        user=os.environ.get("BROWSER_USER", "imauth"),
        profile_dir=os.environ.get(
            "BROWSER_PROFILE_DIR", "/home/imauth/.config/chromium"
        ),
    )
    lifecycle = BrowserLifecycle(browser.start, browser.stop, idle_timeout)
    signal.signal(signal.SIGCHLD, reap_children)
    viewer_thread = start_viewer(bind_address)
    with DemandRelayServer(
        (bind_address, 9223),
        lifecycle,
        ("127.0.0.1", 9222),
        healthy=viewer_thread.is_alive,
    ) as server:

        def stop_server(_signum: int, _frame: FrameType | None) -> None:
            threading.Thread(target=server.shutdown, daemon=True).start()

        signal.signal(signal.SIGTERM, stop_server)
        try:
            server.serve_forever()
        finally:
            lifecycle.close()


if __name__ == "__main__":
    main()
