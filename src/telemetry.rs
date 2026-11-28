// Osthelia — RiotRelay: logs and Sentry
//
// Copyright (c) 2026 Osthelia — RiotRelay
// License: https://github.com/Osthelia/RiotRelay/blob/main/LICENSE.md (Osthelia Free License v2.0)
// Repository: https://github.com/Osthelia/RiotRelay

use std::io::IsTerminal;

use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer};
use tracing::{Level, level_filters::LevelFilter};
use tracing_subscriber::{
    EnvFilter, Layer,
    filter::{FilterExt, filter_fn},
    layer::{Filter, SubscriberExt},
    registry::LookupSpan,
    util::SubscriberInitExt,
};

use crate::sentry_logs::SentryLogLayer;

/// Log target of the one line written per request.
pub const ACCESS_LOG: &str = "access";
/// Name of the span holding a request's log fields.
pub const REQUEST_SPAN: &str = "request";

const DEFAULT_FILTER: &str = "info,sqlx=warn";

/// Starts Sentry, enabled when `SENTRY_DSN` is set (`SENTRY_ENVIRONMENT` is
/// read too). `SENTRY_TRACES_SAMPLE_RATE` is the share of requests whose
/// performance is traced, all of them by default, health checks excepted. Events
/// are flushed when the guard is dropped.
pub fn init_sentry() -> sentry::ClientInitGuard {
    let version = std::env::var("APP_VERSION").unwrap_or_else(|_| "dev".to_string());
    let traces = std::env::var("SENTRY_TRACES_SAMPLE_RATE").ok();
    let rate = sample_rate(traces.as_deref());
    sentry::init(
        sentry::ClientOptions::new()
            .release(format!("riot_relay@{version}"))
            .traces_sampler(move |ctx| trace_rate(ctx.name(), ctx.sampled(), rate)),
    )
}

/// The share of the transaction `name` to trace. Health checks never are, and
/// the decision of a calling service is otherwise followed.
fn trace_rate(name: &str, caller: Option<bool>, rate: f32) -> f32 {
    // Transactions are named after the method and the route.
    let health = name
        .split_once(' ')
        .is_some_and(|(_, route)| route.starts_with("/health"));
    if health {
        0.0
    } else {
        caller.map_or(rate, f32::from)
    }
}

/// A rate between 0 and 1, 1 when unset. Panics on anything else.
fn sample_rate(value: Option<&str>) -> f32 {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => 1.0,
        Some(value) => value
            .parse()
            .ok()
            .filter(|rate| (0.0..=1.0).contains(rate))
            .unwrap_or_else(|| panic!("SENTRY_TRACES_SAMPLE_RATE must be between 0 and 1")),
    }
}

/// Writes logs to stdout (`RUST_LOG` filters them, `LOG_FORMAT=json` makes them
/// structured) and feeds them to Sentry.
pub fn init_logs() {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| DEFAULT_FILTER.to_string());
    let json = std::env::var("LOG_FORMAT").is_ok_and(|format| format == "json");
    let output = if json {
        tracing_subscriber::fmt::layer().json().boxed()
    } else {
        // No colour codes when the output is collected rather than read live.
        tracing_subscriber::fmt::layer()
            .with_ansi(std::io::stdout().is_terminal())
            .boxed()
    };

    // Errors become Sentry events, warnings and infos their breadcrumbs. The
    // access log never raises an event (the failure is logged where it happens),
    // nor does a caught panic (Sentry's panic hook already reports it).
    let errors = ErrorLayer::new().with_filter(filter_fn(|metadata| {
        *metadata.level() == Level::ERROR
            && ![ACCESS_LOG, "tower_http::catch_panic"].contains(&metadata.target())
    }));
    let breadcrumbs = BreadcrumbLayer::new().with_filter(filter_fn(|metadata| {
        // Levels order from ERROR (lowest) to TRACE.
        *metadata.level() <= Level::INFO
    }));

    // Sent whatever `RUST_LOG` says. Successful health checks, written at the
    // debug level, are left out.
    let logs = SentryLogLayer.with_filter(LevelFilter::INFO);

    tracing_subscriber::registry()
        .with(output.with_filter(output_filter(&filter)))
        .with(errors)
        .with(breadcrumbs)
        .with(logs)
        .init();
}

/// `filter`, plus the request span whatever its level, so that warnings and
/// errors keep the request's fields under a stricter filter.
fn output_filter<S>(filter: &str) -> impl Filter<S> + use<S>
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    let request_span = filter_fn(|metadata| metadata.is_span() && metadata.name() == REQUEST_SPAN)
        .with_max_level_hint(LevelFilter::INFO);
    EnvFilter::new(filter).or(request_span)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn every_request_is_traced_by_default() {
        assert_eq!(sample_rate(None), 1.0);
        assert_eq!(sample_rate(Some("")), 1.0);
        assert_eq!(sample_rate(Some("0.25")), 0.25);
    }

    #[test]
    fn health_checks_are_never_traced() {
        assert_eq!(trace_rate("GET /health", None, 1.0), 0.0);
        assert_eq!(trace_rate("GET /health/{game}", Some(true), 1.0), 0.0);
        assert_eq!(trace_rate("GET /val/matches/{id}", None, 0.5), 0.5);
        assert_eq!(trace_rate("GET /val/matches/{id}", Some(false), 0.5), 0.0);
    }

    #[test]
    fn strict_filters_keep_the_request_fields() {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let output = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(move || writer.clone());
        let subscriber =
            tracing_subscriber::registry().with(output.with_filter(output_filter("warn")));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("request", request_id = "abc-123");
            let _entered = span.enter();
            tracing::info!("detail");
            tracing::warn!("problem");
        });

        let log = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("problem"), "{log}");
        assert!(log.contains("abc-123"), "{log}");
        assert!(!log.contains("detail"), "{log}");
    }
}
