use crate::{
    App, accounts,
    auth::{self, Session},
    id,
    store::{self, Action, Chat, File},
};
use anyhow::Context;
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response, Sse, sse::Event},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};
use tokio::time::{sleep, timeout};

pub fn router(app: App) -> Router {
    let admin = Router::new()
        .route("/members", get(accounts::list).post(accounts::manage))
        .route_layer(middleware::from_fn(auth::role::<true>));
    let guests = Router::new()
        .route("/codex/connect", post(accounts::connect))
        .route("/codex/disconnect", post(accounts::disconnect))
        .route_layer(middleware::from_fn(auth::role::<false>));
    let protected = Router::new()
        .merge(admin)
        .merge(guests)
        .route("/me", get(accounts::me))
        .route("/logout", post(auth::logout))
        .route("/models", get(models))
        .route("/chats", get(list))
        .route("/chat/{id}", get(read).post(change))
        .route("/chat/{id}/events", get(events))
        .route(
            "/files",
            post(upload).layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 4096)),
        )
        .route("/files/{id}", get(download))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::guard));
    Router::new()
        .nest("/api", protected)
        .route(
            "/auth/login",
            get(auth::login).layer(middleware::map_response(sign_in_result)),
        )
        .route(
            "/auth/status",
            get(async |State(app): State<App>| {
                Json(json!({"configured": app.google.configured()}))
            }),
        )
        .route(
            "/auth/callback",
            get(auth::callback).layer(middleware::map_response(sign_in_result)),
        )
        .route(
            "/healthz",
            get(async |State(app): State<App>| {
                if sqlx::query("SELECT 1").execute(&app.pool).await.is_ok() {
                    StatusCode::OK
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        )
        .route("/", get(index))
        .route("/c/{id}", get(index))
        .route(
            "/app.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../web/dist/app.js"),
                )
            }),
        )
        .route(
            "/app.css",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("../web/dist/app.css"),
                )
            }),
        )
        .layer(middleware::from_fn(security))
        .with_state(app)
}
async fn index() -> Html<&'static str> {
    Html(include_str!("../web/dist/index.html"))
}
// Only browser navigations to sign-in and callback use this layer. Keep the
// rejection status and discard any provider input in extractor errors.
async fn sign_in_result(response: Response) -> Response {
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        (status, index().await).into_response()
    } else {
        response
    }
}

async fn security(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    h.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'".parse().unwrap());
    r
}
pub(crate) struct Error(anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        if let Some(e) = self.0.downcast_ref::<sqlx::Error>() {
            if matches!(e, sqlx::Error::RowNotFound) {
                return (StatusCode::NOT_FOUND, "Not found").into_response();
            }
            eprintln!("Database error: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, "Database unavailable").into_response();
        }
        (StatusCode::BAD_REQUEST, self.0.to_string()).into_response()
    }
}
pub(crate) type Api<T> = Result<T, Error>;
async fn models(State(a): State<App>, Extension(s): Extension<Session>) -> Api<Json<Vec<String>>> {
    Ok(Json(
        timeout(
            Duration::from_secs(20),
            a.profiles.get(&s.id, s.profile.as_deref())?.models(),
        )
        .await??,
    ))
}
async fn list(State(a): State<App>, Extension(s): Extension<Session>) -> Api<Json<Vec<Value>>> {
    Ok(Json(store::history(&a.pool, &s.id).await?))
}
async fn read(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    Path(key): Path<String>,
) -> Api<Json<Chat>> {
    let mut conn = a.pool.acquire().await?;
    Ok(Json(store::read(&mut conn, &s.id, &key).await?))
}
async fn change(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    Path(key): Path<String>,
    Json(action): Json<Action>,
) -> Api<Json<Chat>> {
    Ok(Json(
        store::change(&a.pool, &a.queue, &s.id, &key, action).await?,
    ))
}
// Each subscriber receives complete snapshots on revision changes. Dropping the
// stream has no effect on the worker. No database connection spans a sleep.
async fn events(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    Path(key): Path<String>,
) -> Api<impl IntoResponse> {
    let _ = read(State(a.clone()), Extension(s.clone()), Path(key.clone())).await?;
    let stream = async_stream::stream! {
     let mut revision=0;
     for _ in 0..600{
      if !s.active(&a.pool).await {break;}
      let Ok(Json(chat))=read(State(a.clone()),Extension(s.clone()),Path(key.clone())).await else{break};
      if revision!=chat.revision{
       revision=chat.revision;
       if let Ok(event)=Event::default().json_data(&chat){yield Ok::<_,Infallible>(event)}
      }
      if chat.run.is_empty(){break}
      sleep(Duration::from_millis(220)).await;
     }
    };
    Ok(Sse::new(stream).keep_alive(Default::default()))
}
fn mime(data: &[u8]) -> Api<&'static str> {
    if data.is_empty() || data.len() > 8 * 1024 * 1024 {
        return Err(anyhow::anyhow!("Select a nonempty file up to 8 MiB").into());
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("image/png");
    }
    if data.starts_with(&[255, 216, 255]) {
        return Ok("image/jpeg");
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Ok("image/webp");
    }
    if data.len() <= 128 * 1024
        && !data.starts_with(b"%PDF-")
        && !data.contains(&0)
        && std::str::from_utf8(data).is_ok()
    {
        return Ok("text/plain");
    }
    Err(anyhow::anyhow!("Use PNG, JPEG, WebP or UTF-8 text up to 128 KiB").into())
}
async fn upload(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    mut multipart: Multipart,
) -> Api<Json<File>> {
    let field = multipart.next_field().await?.context("No file")?;
    let name: String = field
        .file_name()
        .unwrap_or("attachment")
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .take(180)
        .collect();
    let data = field.bytes().await?;
    let file = File {
        id: id(),
        name,
        mime: mime(&data)?.into(),
    };
    a.files.upload(&s.id, &file, data).await?;
    Ok(Json(file))
}
async fn download(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    Path(key): Path<String>,
) -> Api<Response> {
    let (name, mime, data) = a.files.get(&s.id, &key).await?;
    let mode = if mime.starts_with("image/") {
        "inline"
    } else {
        "attachment"
    };
    let quoted: String = url::form_urlencoded::byte_serialize(name.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CONTENT_DISPOSITION,
                format!("{mode}; filename*=UTF-8''{quoted}"),
            ),
        ],
        data,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upload_limits() {
        assert!(mime(&[]).is_err());
        assert!(mime(b"%PDF-1.7 some text").is_err());
        assert!(mime(b"\x00data").is_err());
        assert!(mime(&vec![b'x'; 128 * 1024 + 1]).is_err());
        assert!(mime(&vec![0; 8 * 1024 * 1024 + 1]).is_err());
        assert_eq!(mime(b"hello").ok(), Some("text/plain"));
    }
}
