# syntax=docker/dockerfile:1

FROM python:3.12-slim AS builder

COPY --from=ghcr.io/astral-sh/uv:latest /uv /uvx /bin/

ENV UV_PYTHON_DOWNLOADS=never \
    UV_LINK_MODE=copy

WORKDIR /app

COPY pyproject.toml uv.lock .python-version ./
RUN uv sync --frozen --no-dev --no-install-project

COPY beerstat ./beerstat
COPY migrations ./migrations
COPY static ./static
COPY templates ./templates
COPY main.py migrate.py yoyo.ini ./

FROM python:3.12-slim AS runtime

ENV PYTHONUNBUFFERED=1 \
    PATH="/app/.venv/bin:$PATH"

WORKDIR /app

COPY --from=builder /app/.venv /app/.venv
COPY --from=builder /app/beerstat /app/beerstat
COPY --from=builder /app/migrations /app/migrations
COPY --from=builder /app/static /app/static
COPY --from=builder /app/templates /app/templates
COPY --from=builder /app/main.py /app/migrate.py /app/yoyo.ini ./

EXPOSE 6016
CMD ["uvicorn", "--workers", "3", "--host", "127.0.0.1", "--port", "6016", "beerstat:app"]
