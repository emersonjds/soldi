pub mod auth;
pub mod bills;
pub mod categories;
pub mod cofrinhos;
pub mod error;
pub mod extract;
pub mod limits;
pub mod mail;
pub mod months;
pub mod observability;
pub mod onboarding;
pub mod reports;
pub mod settings;
pub mod transactions;
pub mod web;

use std::path::Path;
use std::time::Duration;

use axum::extract::State;
use axum::http::header::{
    REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::{Json, Router, middleware};
use soldi_types::{Health, Problem};
use sqlx::PgPool;
use tower_http::compression::CompressionLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use crate::error::AppError;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub limiter: std::sync::Arc<limits::Limiter>,
    pub mailer: mail::Mailer,
    /// Where links in e-mails point, without a trailing slash.
    pub public_url: String,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        AppState {
            pool,
            limiter: Default::default(),
            mailer: mail::Mailer::Log,
            public_url: "http://localhost:8080".into(),
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "soldi",
        description = "Personal-finance thermometer API. Authenticate with the `__Host-soldi_session` cookie (`soldi_session` over plain HTTP). Money is a decimal string. Errors are RFC 9457 `application/problem+json`."
    ),
    components(schemas(Problem, soldi_types::transactions::Scope))
)]
struct ApiDoc;

fn api() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(health))
        .merge(auth::handler::router())
        .merge(settings::handler::router())
        .merge(categories::handler::router())
        .merge(cofrinhos::handler::router())
        .merge(bills::handler::router())
        .merge(transactions::handler::router())
        .merge(months::handler::router())
        .merge(onboarding::handler::router())
        .merge(reports::handler::router())
}

/// The API contract, built without a database; `web/openapi.json` is its committed snapshot.
pub fn openapi() -> utoipa::openapi::OpenApi {
    let (_, mut api) = api().split_for_parts();
    document_write_budget(&mut api);
    api
}

/// SOL-137: every signed-in write (it answers 401) spends the per-account write budget, but the
/// recovery writes of [`extract::WRITE_BUDGET_EXEMPT`].
fn document_write_budget(api: &mut utoipa::openapi::OpenApi) {
    use axum::http::Method;
    use utoipa::openapi::{ContentBuilder, Ref, ResponseBuilder};
    let limited = ResponseBuilder::new()
        .description("Rate limited with the account's write budget; wait `Retry-After` seconds")
        .content(
            "application/problem+json",
            ContentBuilder::new()
                .schema(Some(Ref::from_schema_name("Problem")))
                .build(),
        )
        .build();
    for (path, item) in api.paths.paths.iter_mut() {
        let writes = [
            (Method::POST, &mut item.post),
            (Method::PUT, &mut item.put),
            (Method::PATCH, &mut item.patch),
            (Method::DELETE, &mut item.delete),
        ];
        for (method, operation) in writes {
            let Some(operation) = operation else { continue };
            let responses = &mut operation.responses.responses;
            if responses.contains_key("401") && extract::spends_write_budget(&method, path) {
                responses
                    .entry("429".into())
                    .or_insert_with(|| limited.clone().into());
            }
        }
    }
}

/// `web_dir` holds the Next.js export; without an `index.html` there only the API answers.
pub fn app(state: AppState, web_dir: Option<&Path>) -> Router {
    let (router, mut api) = api().split_for_parts();
    document_write_budget(&mut api);
    let router = router
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            Duration::from_secs(30),
        ))
        .merge(SwaggerUi::new("/api/docs").url("/api/openapi.json", api));
    let web_dir = web_dir.filter(|dir| dir.join("index.html").is_file());
    let scripts = web_dir.map(web::inline_script_hashes).unwrap_or_default();
    let policy = HeaderValue::try_from(web::content_security_policy(&scripts))
        .expect("a CSP of ASCII sources and base64 hashes is a valid header");
    let router = match web_dir {
        Some(dir) => {
            let dir = dir.to_path_buf();
            router.fallback(move |request: axum::extract::Request| {
                let dir = dir.clone();
                async move { web::serve(&dir, request).await }
            })
        }
        None => router.fallback(not_found),
    };
    router
        .layer(middleware::from_fn(observability::route_scope))
        .layer(middleware::from_fn(extract::reject_cross_site_writes))
        .layer(middleware::from_fn(extract::redirect_www))
        .layer(SetResponseHeaderLayer::if_not_present(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        // Browsers ignore this header over plain HTTP (RFC 6797), so localhost is unaffected.
        .layer(SetResponseHeaderLayer::if_not_present(
            STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(middleware::from_fn(move |request, next| {
            web::content_security_policy_layer(policy.clone(), request, next)
        }))
        .layer(SetResponseHeaderLayer::if_not_present(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static(
                "camera=(), microphone=(), geolocation=(), payment=(), usb=(), browsing-topics=()",
            ),
        ))
        .layer(CompressionLayer::new())
        .with_state(state)
}

#[utoipa::path(get, path = "/api/health", tag = "health", responses((status = 200, body = Health)))]
async fn health(State(state): State<AppState>) -> Result<Json<Health>, AppError> {
    sqlx::query_scalar!(r#"SELECT 1 AS "one!""#)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(Health {
        status: "ok".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    }))
}

async fn not_found() -> AppError {
    AppError::NotFound
}

/// The calendar day in São Paulo (D13); with the `test-clock` feature, `SOLDI_TODAY` when valid (SOL-187).
pub fn today_sao_paulo() -> chrono::NaiveDate {
    #[cfg(feature = "test-clock")]
    if let Some(day) = fake_today(std::env::var("SOLDI_TODAY").ok().as_deref()) {
        return day;
    }
    sao_paulo_date(chrono::Utc::now())
}

#[cfg(feature = "test-clock")]
fn fake_today(value: Option<&str>) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(value?, "%Y-%m-%d").ok()
}

fn sao_paulo_date(at: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    at.with_timezone(&chrono_tz::America::Sao_Paulo)
        .date_naive()
}

#[cfg(test)]
mod tests {
    use super::sao_paulo_date;

    #[cfg(feature = "test-clock")]
    #[test]
    fn soldi_today_fakes_the_day_only_when_it_is_a_valid_date() {
        use super::fake_today;

        assert_eq!(
            fake_today(Some("2026-11-16")).map(|day| day.to_string()),
            Some("2026-11-16".into())
        );
        assert_eq!(fake_today(Some("2026-02-30")), None);
        assert_eq!(fake_today(Some("16/11/2026")), None);
        assert_eq!(fake_today(None), None);
    }

    #[cfg(not(feature = "test-clock"))]
    #[test]
    fn the_default_build_ignores_soldi_today() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::reads_the_real_day", "--ignored"])
            .env("SOLDI_TODAY", "2000-01-01")
            .status()
            .unwrap();

        assert!(status.success());
    }

    #[test]
    #[ignore = "run by the_default_build_ignores_soldi_today with SOLDI_TODAY set"]
    fn reads_the_real_day() {
        assert_eq!(super::today_sao_paulo(), sao_paulo_date(chrono::Utc::now()));
    }

    #[test]
    fn the_day_turns_at_midnight_in_sao_paulo() {
        let at = |text: &str| text.parse().unwrap();

        assert_eq!(
            sao_paulo_date(at("2026-11-06T02:59:59Z")).to_string(),
            "2026-11-05"
        );
        assert_eq!(
            sao_paulo_date(at("2026-11-06T03:00:00Z")).to_string(),
            "2026-11-06"
        );
    }
}
