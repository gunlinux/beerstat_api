from collections.abc import Awaitable, Callable
from typing import cast

import aiosqlite

from beerstat.performance import TimedConnection
from beerstat.settings import Settings


async def sqlite_connection(db_uri: str) -> aiosqlite.Connection:
    conn = await aiosqlite.connect(db_uri)
    await conn.execute("PRAGMA foreign_keys = ON")
    await conn.execute("PRAGMA journal_mode = WAL")
    conn.row_factory = aiosqlite.Row
    return conn


def make_connection_factory(
    settings: Settings,
) -> Callable[[], Awaitable[aiosqlite.Connection]]:
    async def factory() -> aiosqlite.Connection:
        conn = await sqlite_connection(settings.sqlite_uri)
        if not settings.sentry_dsn:
            return conn
        return cast(
            aiosqlite.Connection,
            TimedConnection(
                conn,
                dsn=settings.sentry_dsn,
                sample_rate=settings.sentry_traces_sample_rate,
            ),
        )

    return factory
