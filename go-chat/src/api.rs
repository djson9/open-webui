use crate::{
    App, auth, id,
    store::{self, Action, Chat, File},
};
use anyhow::Context;
use axum::{
    Json, Router,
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
    let protected = Router::new()
        .route(
            "/api/me",
            get(async |State(app): State<App>| Json(json!({"owner":app.google.owner}))),
        )
        .route("/api/logout", post(async || StatusCode::NO_CONTENT))
        .route("/api/models", get(models))
        .route("/api/chats", get(list))
        .route("/api/chat/{id}", get(read).post(change))
        .route("/api/chat/{id}/events", get(events))
        .route(
            "/api/files",
            post(upload).layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 4096)),
        )
        .route("/api/files/{id}", get(download))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::guard));
    Router::new()
        .merge(protected)
        .route("/auth/login", get(auth::login))
        .route(
            "/auth/status",
            get(async |State(app): State<App>| {
                Json(json!({"configured": app.google.configured()}))
            }),
        )
        .route("/auth/callback", get(auth::callback))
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
async fn security(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    h.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'self'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'".parse().unwrap());
    r
}
struct Error(anyhow::Error);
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
type Api<T> = Result<T, Error>;
async fn models(State(a): State<App>) -> Api<Json<Vec<String>>> {
    Ok(Json(
        timeout(Duration::from_secs(20), a.provider.models()).await??,
    ))
}
async fn list(State(a): State<App>) -> Api<Json<Vec<Value>>> {
    Ok(Json(store::history(&a.pool, &a.google.owner).await?))
}
async fn read(State(a): State<App>, Path(key): Path<String>) -> Api<Json<Chat>> {
    let mut conn = a.pool.acquire().await?;
    Ok(Json(store::read(&mut conn, &a.google.owner, &key).await?))
}
async fn change(
    State(a): State<App>,
    Path(key): Path<String>,
    Json(action): Json<Action>,
) -> Api<Json<Chat>> {
    Ok(Json(
        store::change(&a.pool, &a.queue, &a.google.owner, &key, action).await?,
    ))
}
// Each subscriber receives complete snapshots on revision changes. Dropping the
// stream has no effect on the worker. No database connection spans a sleep.
async fn events(State(a): State<App>, Path(key): Path<String>) -> impl IntoResponse {
    let stream = async_stream::stream! {
     let mut revision=0;
     for _ in 0..600{
      let Ok(Json(chat))=read(State(a.clone()),Path(key.clone())).await else{break};
      if revision!=chat.revision{
       revision=chat.revision;
       if let Ok(event)=Event::default().json_data(&chat){yield Ok::<_,Infallible>(event)}
      }
      if chat.run.is_empty(){break}
      sleep(Duration::from_millis(220)).await;
     }
    };
    Sse::new(stream).keep_alive(Default::default())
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
async fn upload(State(a): State<App>, mut multipart: Multipart) -> Api<Json<File>> {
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
    sqlx::query("INSERT INTO files(owner,id,name,mime,data) VALUES(?,?,?,?,?)")
        .bind(&a.google.owner)
        .bind(&file.id)
        .bind(&file.name)
        .bind(&file.mime)
        .bind(data.as_ref())
        .execute(&a.pool)
        .await?;
    Ok(Json(file))
}
async fn download(State(a): State<App>, Path(key): Path<String>) -> Api<Response> {
    let (name, mime, data) = store::file(&a.pool, &a.google.owner, &key).await?;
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
