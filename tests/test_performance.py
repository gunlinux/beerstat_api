import json

from beerstat.performance import (
    _normalize_host,
    build_batch_envelope,
    build_envelope,
    db_transaction_name,
)


def test_envelope_is_bugs_compatible():
    built = build_envelope(
        "https://abc123@bugs.gunlinux.ru/7",
        "bs.gunlinux.ru /",
        "http.server",
        "GET",
        "ok",
        0.0123,
        event_id="a" * 32,
    )
    assert built is not None
    url, key, body = built
    assert url == "https://bugs.gunlinux.ru/api/7/envelope/"
    assert key == "abc123"
    lines = body.decode().splitlines()
    assert json.loads(lines[0])["event_id"] == "a" * 32
    assert json.loads(lines[1])["type"] == "transaction"
    txn = json.loads(lines[2])
    assert txn["transaction"] == "bs.gunlinux.ru /"
    assert txn["start_timestamp"] == -0.0123
    assert txn["timestamp"].endswith("Z")


def test_batch_envelope_contains_all_transactions():
    built = build_batch_envelope(
        "https://abc123@bugs.gunlinux.ru/7",
        [
            ("bs.gunlinux.ru /", "http.server", "GET", "ok", 0.01),
            ("bs.gunlinux.ru DB SELECT donates", "db.query", "", "ok", 0.002),
        ],
    )
    assert built is not None
    lines = built[2].decode().splitlines()
    assert json.loads(lines[1])["type"] == "transaction"
    assert json.loads(lines[2])["transaction"] == "bs.gunlinux.ru /"
    assert json.loads(lines[3])["type"] == "transaction"
    second = json.loads(lines[4])
    assert second["transaction"] == "bs.gunlinux.ru DB SELECT donates"
    assert second["start_timestamp"] == -0.002


def test_db_names_and_host():
    assert (
        db_transaction_name('SELECT * FROM "donates" WHERE id = ?')
        == "bs.gunlinux.ru DB SELECT donates"
    )
    assert (
        db_transaction_name('UPDATE "widgets" SET title = ?')
        == "bs.gunlinux.ru DB UPDATE widgets"
    )
    assert _normalize_host("127.0.0.1:6016") == "bs.gunlinux.ru"
    assert _normalize_host("bs.gunlinux.ru:443") == "bs.gunlinux.ru"
