//! Structured JSON tracing initialization matching `src/core/logger.ts`.

use std::fmt;

use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::EnvFilter;

use crate::config::LogLevel;

struct JsonFieldVisitor<'a> {
    map: &'a mut Map<String, Value>,
}

impl Visit for JsonFieldVisitor<'_> {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.map.insert(field.name().to_owned(), Value::Bool(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.map
            .insert(field.name().to_owned(), Value::Number(value.into()));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.map
            .insert(field.name().to_owned(), Value::Number(value.into()));
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        let num = serde_json::Number::from_f64(value)
            .map(Value::Number)
            .unwrap_or(Value::Null);
        self.map.insert(field.name().to_owned(), num);
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let key = if field.name() == "message" {
            "msg"
        } else {
            field.name()
        };
        self.map
            .insert(key.to_owned(), Value::String(value.to_owned()));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let key = if field.name() == "message" {
            "msg"
        } else {
            field.name()
        };
        self.map
            .insert(key.to_owned(), Value::String(format!("{value:?}")));
    }
}

pub struct JsonEventFormatter;

impl<S, N> FormatEvent<S, N> for JsonEventFormatter
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        let mut map = Map::new();
        map.insert(
            "service".to_owned(),
            Value::String("sport-reporter".to_owned()),
        );
        map.insert(
            "level".to_owned(),
            Value::String(meta.level().as_str().to_ascii_lowercase()),
        );
        map.insert(
            "time".to_owned(),
            Value::String(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)),
        );
        map.insert("target".to_owned(), Value::String(meta.target().to_owned()));

        let mut visitor = JsonFieldVisitor { map: &mut map };
        event.record(&mut visitor);

        let line = serde_json::to_string(&Value::Object(map)).map_err(|_| fmt::Error)?;
        writeln!(writer, "{line}")
    }
}

pub fn build_env_filter(level: LogLevel) -> EnvFilter {
    EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(level.to_tracing_directive()))
}

/// Initializes the global structured JSON logger, returning an error if already initialized.
pub fn try_init_logger(level: LogLevel) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(build_env_filter(level))
        .event_format(JsonEventFormatter)
        .try_init()
}

/// Initializes the global structured JSON logger (idempotent — ignores already-initialized error).
pub fn init_logger(level: LogLevel) {
    let _ = try_init_logger(level);
}
