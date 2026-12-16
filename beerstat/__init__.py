import logging
from contextlib import asynccontextmanager

import sentry_sdk
from aiosqlitepool import SQLiteConnectionPool
from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse
from fastapi.staticfiles import StaticFiles
from sentry_sdk.integrations.logging import LoggingIntegration

from beerstat.api.v1.admin import admin_router
from beerstat.api.v1.donates import donates_router
from beerstat.api.v1.widgets import widgets_router
from beerstat.api.v1.widgets_page import widgets_page
from beerstat.domain.exceptions import DomainError, NotFoundError
from beerstat.infrastructure.factory import RepoFactory
from beerstat.infrastructure.sqlite import make_connection_factory
from beerstat.performance import PerformanceMiddleware
from beerstat.settings import Settings


async def _not_found_handler(request: Request, exc: Exception) -> JSONResponse:
    return JSONResponse(
        status_code=404,
        content={"error": "not_found", "detail": str(exc) or type(exc).__name__},
    )


async def _domain_error_handler(request: Request, exc: Exception) -> JSONResponse:
    return JSONResponse(
        status_code=500,
        content={"error": "domain_error", "detail": str(exc) or type(exc).__name__},
    )


def create_app(settings: Settings | None = None) -> FastAPI:
    _settings = settings or Settings.model_validate({})
    if _settings.sentry_dsn:
        sentry_sdk.init(
            dsn=_settings.sentry_dsn,
            environment="production",
            integrations=[
                LoggingIntegration(
                    level=logging.INFO,
                    event_level=logging.WARNING,
                ),
            ],
        )

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        db_pool = SQLiteConnectionPool(
            connection_factory=make_connection_factory(_settings),  # pyright: ignore[reportArgumentType]
            pool_size=10,
        )  # pyright: ignore[reportArgumentType]
        app.state.db_pool = db_pool
        app.state.settings = _settings
        app.state.repo_factory = RepoFactory(db_pool)
        yield
        await db_pool.close()

    app = FastAPI(lifespan=lifespan)
    if _settings.sentry_dsn:
        app.add_middleware(
            PerformanceMiddleware,
            dsn=_settings.sentry_dsn,
            sample_rate=_settings.sentry_traces_sample_rate,
        )
    app.add_exception_handler(NotFoundError, _not_found_handler)
    app.add_exception_handler(DomainError, _domain_error_handler)
    app.include_router(donates_router)
    app.include_router(widgets_router, prefix="/widget")
    app.include_router(widgets_page, prefix="/page")
    app.include_router(admin_router, prefix="/admin")
    app.mount("/static", StaticFiles(directory="static"), name="static")
    return app


app = create_app()
