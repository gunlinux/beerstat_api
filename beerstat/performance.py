"""Sentry performance envelopes compatible with bugs.gunlinux.ru.

bugs.gunlinux.ru reads `timestamp` as an RFC 3339 string for display, but
computes duration as `(timestamp.as_f64() or 0.0 - start_timestamp)`. We keep
`timestamp` as RFC 3339 and encode the measured duration as a negative
`start_timestamp`, so the tracker stores the real millisecond duration while
Last Seen keeps working.
"""

from __future__ import annotations

import http.client
import json
import logging
import queue
import random
import ssl
import threading
import time
import urllib.parse
import uuid
from datetime import UTC, datetime
from typing import Any

logger = logging.getLogger(__name__)

SERVICE_HOST = "bs.gunlinux.ru"


def _status_name(status: int) -> str:
    if status == 401:
        return "unauthenticated"
    if status == 403:
        return "permission_denied"
    if status == 404:
        return "not_found"
    if status == 409:
        return "already_exists"
    if status == 429:
        return "resource_exhausted"
    if 400 <= status < 500:
        return "invalid_argument"
    if status == 501:
        return "unimplemented"
    if status == 503:
        return "unavailable"
    if 500 <= status < 600:
        return "internal_error"
    if 200 <= status < 300:
        return "ok"
    return "unknown_error"


def _normalize_host(host: str | None) -> str:
    if not host:
        return SERVICE_HOST
    host = host.split(":", 1)[0]
    if host in ("127.0.0.1", "localhost"):
        return SERVICE_HOST
    return host


def db_transaction_name(statement: str, service_host: str = SERVICE_HOST) -> str:
    clean = statement.replace('"', " ")
    tokens = clean.split()
    op = tokens[0].upper() if tokens else "QUERY"
    table = None
    for index in range(len(tokens) - 1):
        if tokens[index].upper() in ("FROM", "INTO", "UPDATE", "JOIN"):
            candidate = tokens[index + 1].strip(",;()")
            if candidate and not candidate.startswith("("):
                table = candidate
                break
    if table:
        return f"{service_host} DB {op} {table}"
    return f"{service_host} DB {op}"


def _envelope_target(dsn: str) -> tuple[str, str] | None:
    parsed = urllib.parse.urlparse(dsn)
    if not parsed.scheme or not parsed.netloc or not parsed.username:
        return None
    project_id = parsed.path.strip("/")
    if not project_id:
        return None
    host = parsed.hostname or ""
    if parsed.port:
        host = f"{host}:{parsed.port}"
    return f"{parsed.scheme}://{host}/api/{project_id}/envelope/", parsed.username


def _transaction_item(
    name: str,
    op: str,
    method: str,
    status: str,
    duration_secs: float,
    environment: str,
    release: str,
    event_id: str | None = None,
) -> tuple[str, bytes]:
    event_id = event_id or uuid.uuid4().hex
    timestamp = (
        datetime.now(UTC).isoformat(timespec="milliseconds").replace("+00:00", "Z")
    )
    transaction = {
        "event_id": event_id,
        "transaction": name,
        "start_timestamp": -duration_secs,
        "timestamp": timestamp,
        "platform": "python",
        "environment": environment,
        "release": release,
        "contexts": {
            "trace": {
                "op": op,
                "status": status,
                "trace_id": uuid.uuid4().hex,
            }
        },
    }
    if method:
        transaction["request"] = {"method": method}
    payload = json.dumps(transaction, separators=(",", ":")).encode()
    item_header = json.dumps(
        {"type": "transaction", "length": len(payload)}, separators=(",", ":")
    ).encode()
    return event_id, item_header + b"\n" + payload + b"\n"


def build_envelope(
    dsn: str,
    name: str,
    op: str,
    method: str,
    status: str,
    duration_secs: float,
    *,
    environment: str = "production",
    release: str = "beerstat-api@0.1.0",
    event_id: str | None = None,
) -> tuple[str, str, bytes] | None:
    target = _envelope_target(dsn)
    if target is None:
        return None
    url, key = target
    event_id, item = _transaction_item(
        name, op, method, status, duration_secs, environment, release, event_id
    )
    header = json.dumps({"event_id": event_id}, separators=(",", ":")).encode()
    return url, key, header + b"\n" + item


def build_batch_envelope(
    dsn: str,
    entries: list[tuple[str, str, str, str, float]],
    *,
    environment: str = "production",
    release: str = "beerstat-api@0.1.0",
) -> tuple[str, str, bytes] | None:
    target = _envelope_target(dsn)
    if target is None or not entries:
        return None
    url, key = target
    header = json.dumps({"event_id": uuid.uuid4().hex}, separators=(",", ":")).encode()
    parts = [header + b"\n"]
    for name, op, method, status, duration_secs in entries:
        _, item = _transaction_item(
            name, op, method, status, duration_secs, environment, release
        )
        parts.append(item)
    return url, key, b"".join(parts)


class _EnvelopeSender:
    def __init__(self) -> None:
        self._conn: http.client.HTTPConnection | None = None
        self._conn_key: tuple[str, str, int] | None = None

    def _connect(self, parsed: urllib.parse.ParseResult) -> http.client.HTTPConnection:
        scheme = parsed.scheme
        host = parsed.hostname or ""
        port = parsed.port or (443 if scheme == "https" else 80)
        key = (scheme, host, port)
        if self._conn is not None and self._conn_key == key:
            return self._conn
        self.close()
        if scheme == "https":
            self._conn = http.client.HTTPSConnection(
                host, port, timeout=3, context=ssl.create_default_context()
            )
        else:
            self._conn = http.client.HTTPConnection(host, port, timeout=3)
        self._conn_key = key
        return self._conn

    def close(self) -> None:
        if self._conn is not None:
            try:
                self._conn.close()
            except Exception:  # noqa: BLE001
                pass
        self._conn = None
        self._conn_key = None

    def post(self, url: str, key: str, body: bytes) -> None:
        parsed = urllib.parse.urlparse(url)
        path = parsed.path or "/"
        if parsed.query:
            path = f"{path}?{parsed.query}"
        headers = {
            "X-Sentry-Auth": f"Sentry sentry_version=7, sentry_key={key}",
            "Content-Type": "application/x-sentry-envelope",
        }
        for attempt in range(2):
            try:
                conn = self._connect(parsed)
                conn.request("POST", path, body=body, headers=headers)
                response = conn.getresponse()
                response.read()
                return
            except Exception as exc:  # noqa: BLE001
                self.close()
                if attempt == 1:
                    logger.debug("sentry performance send failed: %s", exc)


_queue: queue.SimpleQueue[tuple] = queue.SimpleQueue()
_worker_lock = threading.Lock()
_worker_started = False


def _sender_loop() -> None:
    sender = _EnvelopeSender()
    while True:
        first = _queue.get()
        batch = [first]
        deadline = time.monotonic() + 0.1
        while len(batch) < 200:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            try:
                batch.append(_queue.get(timeout=remaining))
            except queue.Empty:
                break
        try:
            dsn, environment, release = batch[0][0], batch[0][1], batch[0][2]
            entries = [item[3:] for item in batch]
            built = build_batch_envelope(
                dsn, entries, environment=environment, release=release
            )
            if built is not None:
                url, key, body = built
                sender.post(url, key, body)
        except Exception as exc:  # noqa: BLE001
            logger.debug("sentry performance worker error: %s", exc)


def _ensure_worker() -> None:
    global _worker_started
    if _worker_started:
        return
    with _worker_lock:
        if not _worker_started:
            threading.Thread(target=_sender_loop, daemon=True).start()
            _worker_started = True


def record_transaction(
    dsn: str,
    environment: str,
    sample_rate: float,
    name: str,
    op: str,
    method: str = "",
    status: str = "ok",
    duration_secs: float = 0.0,
    release: str = "beerstat-api@0.1.0",
) -> None:
    if not dsn or sample_rate <= 0.0:
        return
    if sample_rate < 1.0 and random.random() >= sample_rate:  # noqa: S311
        return
    _ensure_worker()
    _queue.put(
        (dsn, environment, release, name, op, method, status, duration_secs)
    )


class PerformanceMiddleware:
    def __init__(
        self,
        app,
        *,
        dsn: str,
        sample_rate: float = 1.0,
        environment: str = "production",
        release: str = "beerstat-api@0.1.0",
        service_host: str = SERVICE_HOST,
    ):
        self.app = app
        self.dsn = dsn
        self.sample_rate = sample_rate
        self.environment = environment
        self.release = release
        self.service_host = service_host

    async def __call__(self, scope, receive, send):
        if scope["type"] != "http" or not self.dsn:
            await self.app(scope, receive, send)
            return
        started = time.perf_counter()
        status_code = 500
        duration: float | None = None

        async def send_wrapper(message):
            nonlocal status_code, duration
            if message["type"] == "http.response.start":
                status_code = int(message["status"])
                duration = time.perf_counter() - started
            await send(message)

        try:
            await self.app(scope, receive, send_wrapper)
        finally:
            if duration is None:
                duration = time.perf_counter() - started
            headers = dict(scope.get("headers") or [])
            host = _normalize_host(
                headers.get(b"host", b"").decode("latin-1") or None
            )
            if host not in (SERVICE_HOST, "bs.gunlinux.ru"):
                host = self.service_host
            route = scope.get("route")
            path = getattr(route, "path", None) or scope.get("path", "/")
            record_transaction(
                self.dsn,
                self.environment,
                self.sample_rate,
                f"{host} {path}",
                "http.server",
                method=scope.get("method", ""),
                status=_status_name(status_code),
                duration_secs=duration,
                release=self.release,
            )


class TimedConnection:
    """Proxy over an aiosqlite connection recording SQL statement durations."""

    def __init__(
        self,
        connection: Any,
        *,
        dsn: str,
        sample_rate: float,
        environment: str = "production",
        release: str = "beerstat-api@0.1.0",
        service_host: str = SERVICE_HOST,
    ):
        self._connection = connection
        self._dsn = dsn
        self._sample_rate = sample_rate
        self._environment = environment
        self._release = release
        self._service_host = service_host

    def _record(self, statement: str, started: float) -> None:
        if not self._dsn:
            return
        record_transaction(
            self._dsn,
            self._environment,
            self._sample_rate,
            db_transaction_name(statement, self._service_host),
            "db.query",
            duration_secs=time.perf_counter() - started,
            release=self._release,
        )

    async def execute(self, sql: str, parameters: Any = None):
        started = time.perf_counter()
        try:
            if parameters is None:
                return await self._connection.execute(sql)
            return await self._connection.execute(sql, parameters)
        finally:
            self._record(sql, started)

    async def executemany(self, sql: str, parameters: Any):
        started = time.perf_counter()
        try:
            return await self._connection.executemany(sql, parameters)
        finally:
            self._record(sql, started)

    async def executescript(self, sql_script: str):
        started = time.perf_counter()
        try:
            return await self._connection.executescript(sql_script)
        finally:
            self._record(sql_script, started)

    def __getattr__(self, name: str):
        return getattr(self._connection, name)
