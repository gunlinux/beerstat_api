from pydantic import Field
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    sqlite_uri: str = Field("beer.db")
    showtime: int = Field(30)
    sentry_dsn: str = Field("")
    sentry_traces_sample_rate: float = Field(1.0)

    model_config = SettingsConfigDict(
        env_file=".env", env_file_encoding="utf-8", extra="ignore"
    )
