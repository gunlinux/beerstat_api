# beerstat_api

Rust (axum + sqlx/SQLite) API, widgets and admin UI for beer donation statistics (`bs.gunlinux.ru`).
Reads the SQLite DB populated by `beerstat` (default SQLite URI `beer.db`; prod `/data/mydatabase.db`).

## Endpoints

- `POST /donate` — add donation (`{name, value, date, commentary?}`, `value > 0`)
- `GET /balance` — total donations
- `GET /donations/last` — last 10 positive donations (JSON, or HTMX table with `HX-Request: true`)
- `GET /donations/top`, `GET /donations/top/month` — top 5 donators (JSON or HTMX)
- `POST /widget/`, `GET /widget/`, `GET /widget/{id}` — widget playlist API (HTMX fragment when `HX-Request: true`)
- `GET /page/`, `GET /page/donations`, `GET /page/{id}` — OBS pages
- `/admin/...` — server-rendered admin for widgets and donations
- `/static/*` — CSS

## Configuration

- `SQLITE_URI` — default `beer.db`
- `SHOWTIME` — default widget showtime seconds (default 30)
- `SENTRY_DSN`, `SENTRY_TRACES_SAMPLE_RATE`
- `HOST` / `PORT` — default `127.0.0.1:6016`

Schema and default widgets are created/updated idempotently on startup; existing SQLite data is preserved.

## Development

```bash
make build
make test
make lint
make format
```

## Deployment

GitHub Actions (`CI` → `Deploy`) builds and pushes `gunlinuxloki/beerstat_api:<sha>` and runs
`.github/deploy.sh` on `gunlinux.ru` (`bs.gunlinux.ru.service`, `--network host`, DB volume mounted at `/data`).
