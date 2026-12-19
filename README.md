# beerstat_api

Rust (axum + sqlx/SQLite + minijinja) API, widgets and admin UI for beer donation statistics.

Production: **https://bs.gunlinux.ru**. Reads the SQLite DB populated by `beerstat` (default `SQLITE_URI=beer.db`; prod `/data/mydatabase.db`).

## Quick access

- **Public URL:** `https://bs.gunlinux.ru` (nginx → `127.0.0.1:6016` on `gunlinux.ru`)
- **Auth:** none for the public API/pages/admin — the service is protected at the nginx/network level.
- **SSH host:** `ssh -p 187 loki@gunlinux.ru`
- **JSON API:** `curl -s https://bs.gunlinux.ru/balance`

```bash
# current balance
curl -s https://bs.gunlinux.ru/balance

# last 10 positive donations (JSON)
curl -s https://bs.gunlinux.ru/donations/last

# HTMX/HTML fragment instead of JSON — send HX-Request: true
curl -s -H 'HX-Request: true' https://bs.gunlinux.ru/donations/last

# top 5 donators (all time / last 30 days)
curl -s https://bs.gunlinux.ru/donations/top
curl -s https://bs.gunlinux.ru/donations/top/month

# add a donation
curl -s -X POST https://bs.gunlinux.ru/donate \
  -H 'Content-Type: application/json' \
  -d '{
    "name": "Alice",
    "value": 100.0,
    "date": "2026-12-18T12:00:00Z",
    "commentary": "for beer"
  }'

# widgets playlist (ordered by "order", id)
curl -s https://bs.gunlinux.ru/widget/
curl -s https://bs.gunlinux.ru/widget/7

# OBS pages
curl -s https://bs.gunlinux.ru/page/
curl -s https://bs.gunlinux.ru/page/donations
```

Admin UI in a browser:

- Widgets: https://bs.gunlinux.ru/admin/
- Donations: https://bs.gunlinux.ru/admin/donations/

## Endpoints

| Method | Path | Description |
| --- | --- | --- |
| POST | `/donate` | create donation (`name`, `value > 0`, `date`, optional `commentary`), `201` |
| GET | `/balance` | `{"total": <sum>}`; `0.0` when empty |
| GET | `/donations/last` | last 10 donations with `value > 0`, newest by `date`; JSON or HTML fragment when `HX-Request: true` |
| GET | `/donations/top` | top 5 donators by sum of positive donations |
| GET | `/donations/top/month` | same, only donations with `date >= now - 30 days` |
| POST | `/widget/` | create widget (`name`, `timeout > 0`, optional `showtime > 0` default `SHOWTIME`, `template`, optional `order` default 0), `201` |
| GET | `/widget/` | list widgets ordered by `order`, `id` |
| GET | `/widget/{id}` | widget JSON; with `HX-Request: true` returns rendered template HTML |
| GET | `/page/` | OBS playlist page |
| GET | `/page/donations` | OBS donations page |
| GET | `/page/{id}` | same as `/widget/{id}` for OBS |
| GET | `/admin/` | admin widget list |
| GET/POST | `/admin/widget/new` | create widget form |
| GET | `/admin/widget/{id}/preview` | widget preview page |
| GET | `/admin/widget/{id}/preview/frame` | preview iframe |
| GET/POST | `/admin/widget/{id}/edit` | edit widget form |
| DELETE | `/admin/widget/{id}` | delete widget (`200` / `404`) |
| GET/POST | `/admin/donations/new` | create donation form |
| GET | `/admin/donations/?page=N` | paginated donations (20 per page) |
| GET/POST | `/admin/donations/{id}/edit` | edit donation form |
| DELETE | `/admin/donations/{id}` | delete donation (`200` / `404`) |

`/static/*` is served directly by nginx from the repo checkout (`deploy/nginx/bs.gunlinux.ru-static.conf`), not by the Rust service.

Notes:

- Dates accept ISO 8601 (`2026-12-18T12:00:00Z`, `2026-12-18T12:00`, with or without offset) and are stored in PostgreSQL as UTC text.
- Empty donor `name` is stored/returned as `Anonym`. Widget `showtime` defaults to `SHOWTIME` (30).
- Errors: `404 {"error":"not_found","detail":"WidgetNotFoundError" | "DonateNotFoundError"}`;
  internal/domain errors: `500 {"error":"domain_error","detail":"..."}`.
- JSON `donate` rejects `value <= 0` with `422`; JSON widget creation rejects `timeout <= 0` / `showtime <= 0` with `422`.
- HTMX endpoints check `HX-Request: true` and return `text/html`; without the header they return JSON.

## Configuration

Environment variables (`.env` is loaded at startup if present):

- `DATABASE_URL` — PostgreSQL DSN; prod `postgresql://beerstat_api:…@127.0.0.1:5433/beerstat_api` (from `.env`), default `postgresql://postgres:postgres@localhost:5432/beerstat_api`
- `SHOWTIME` — default widget showtime in seconds, default `30`
- `SENTRY_DSN`, `SENTRY_TRACES_SAMPLE_RATE`
- `HOST` / `PORT` — default `127.0.0.1:6016`

## Production layout

- **Host:** `gunlinux.ru`
- **Repo checkout:** `/home/loki/projects/bot/beerstat_api`
- **Env file:** `/home/loki/projects/bot/beerstat_api/.env` (mode 600; `DATABASE_URL`, `SENTRY_DSN`)
- **Systemd unit:** `bs.gunlinux.ru.service` (`deploy/bs.gunlinux.ru.service`)
- **Container:** `beerstat_api`, image `gunlinuxloki/beerstat_api:<sha7>`, `--network host`
- **Bind:** `127.0.0.1:6016`
- **nginx:** `https://bs.gunlinux.ru` → `127.0.0.1:6016`; `/static/` and `/favicon.ico` handled directly by nginx (included from `/etc/nginx/snippets/bs.gunlinux.ru-static.conf`)
- **PostgreSQL:** shared `db` container on `127.0.0.1:5433`, dedicated database/role `beerstat_api`
- **Sentry:** project `/7` (`SENTRY_DSN`); WARNING/ERROR and performance transactions report to `bugs.gunlinux.ru`
- **Templates:** embedded into the binary at compile time via minijinja; `static/` is served by nginx from `/home/loki/projects/bot/beerstat_api/static`

## Data safety

- Schema setup on startup is idempotent: `CREATE TABLE IF NOT EXISTS` for `donations`/`widgets`, seeds default widgets
  with `ON CONFLICT (id) DO NOTHING` (IDs 7, 9, 10, 11), and syncs identity sequences. Existing rows are never overwritten or dropped.
- One-time migration from the legacy SQLite file:
  ```bash
  beerstat-api --migrate-from-sqlite /path/to/mydatabase.db
  ```
  It upserts donations/widgets preserving IDs and syncs the PostgreSQL identity sequences; it is safe to re-run.
- Before deploying or changing schema, back up the Postgres database:
  ```bash
  ssh -p 187 loki@gunlinux.ru 'docker exec db pg_dump -U beerstat_api -d beerstat_api -Fc > /home/loki/backups/beerstat_api-$(date +%Y%m%d-%H%M%S).dump'
  ```

## Development

```bash
make build     # cargo build --release --locked
make test      # cargo test --locked (requires TEST_DATABASE_URL for PostgreSQL tests)
make lint      # cargo fmt --check && clippy -D warnings
make format    # cargo fmt
```

## Deployment / operations

Pushing to `main` runs GitHub Actions `CI` (fmt, clippy, tests), then `Deploy to Server` builds/pushes
`gunlinuxloki/beerstat_api:<sha7>` and runs `.github/deploy.sh` on `gunlinux.ru`, which resets the checkout,
installs/restarts `bs.gunlinux.ru.service`, and verifies the `beerstat_api` container is running.

```bash
ssh -p 187 loki@gunlinux.ru 'systemctl status bs.gunlinux.ru.service'
ssh -p 187 loki@gunlinux.ru 'journalctl -u bs.gunlinux.ru.service -n 100 --no-pager'
ssh -p 187 loki@gunlinux.ru 'sudo systemctl restart bs.gunlinux.ru.service'
```

Rollback: set a previous image tag in the unit (`deploy/bs.gunlinux.ru.service`) or redeploy a previous commit.
