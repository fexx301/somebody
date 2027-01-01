//! The website and its few questions and answers. Nothing here is logged, and no address is written down.

use crate::{address, book::Book, pretend::Pretend, Problem};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Semaphore;
use tower_http::services::ServeDir;

/// A ballot is 339 KB.
const MOST_BYTES: usize = 400_000;
/// Things one connection may send in a minute. The fullest paper and the largest card make 30 ballots.
const MOST_PER_MINUTE: u32 = 60;
/// Ballots waiting to be checked before new ones are asked to come back.
const QUEUE: usize = 64;

pub struct App {
    pub book: Arc<Book>,
    pub pretend: Option<Arc<Pretend>>,
    checking: Semaphore,
    waiting: Semaphore,
    /// Who sent how much in this minute, in memory only.
    recent: Mutex<HashMap<IpAddr, u32>>,
}

impl App {
    pub fn new(book: Arc<Book>, pretend: Option<Arc<Pretend>>) -> Self {
        let processors = std::thread::available_parallelism().map_or(2, |n| n.get());
        App { book, pretend, checking: Semaphore::new(processors), waiting: Semaphore::new(QUEUE), recent: Mutex::default() }
    }

    fn too_many(&self, from: IpAddr) -> bool {
        let mut recent = self.recent.lock().unwrap();
        let sent = recent.entry(from).or_insert(0);
        *sent += 1;
        *sent > MOST_PER_MINUTE
    }

    /// Forgets every network address, once a minute.
    pub async fn forget(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            *self.recent.lock().unwrap() = HashMap::new();
        }
    }
}

pub fn router(app: Arc<App>, site: &std::path::Path) -> Router {
    let sending = Router::new()
        .route("/api/cards", post(register))
        .route("/api/ballots", post(cast))
        .route("/api/pretend", post(pretend))
        .layer(DefaultBodyLimit::max(MOST_BYTES))
        .layer(middleware::from_fn_with_state(app.clone(), not_too_many));
    Router::new()
        .route("/api/ballot", get(status))
        .route("/api/cards", get(cards))
        .route("/api/file", get(file))
        .route("/api/results", get(results))
        .route("/api/ballots/{tag}", get(ballot))
        .route("/api/pretend/v1/blocks/{height}", get(pretend_block))
        .route("/api/pretend/voters", get(pretend_voters))
        .merge(sending)
        .with_state(app)
        .fallback_service(ServeDir::new(site))
        .layer(middleware::from_fn(careful))
}

/// The site by itself, for when there is no ballot.
pub fn site(site: &std::path::Path) -> Router {
    let none = || async { not_yet("There is no ballot right now.") };
    Router::new().route("/api/{*rest}", get(none)).fallback_service(ServeDir::new(site)).layer(middleware::from_fn(careful))
}

/// Says no in words, as `{"problem": "..."}`.
impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "problem": self.0 }))).into_response()
    }
}

fn not_yet(what: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "problem": what }))).into_response()
}

/// The page may only run our own code and talk to us and to the public block explorer it checks us against.
async fn careful(request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let set = |h: &mut HeaderMap, name, value: &'static str| h.insert(name, HeaderValue::from_static(value));
    let h = response.headers_mut();
    set(
        h,
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; style-src 'self'; font-src 'self'; \
         img-src 'self' data:; connect-src 'self' https://api.noidium.com; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    );
    set(h, header::REFERRER_POLICY, "no-referrer");
    set(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if api {
        set(h, header::CACHE_CONTROL, "no-store");
    }
    response
}

async fn not_too_many(
    State(app): State<Arc<App>>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    // behind our own proxy, the visitor is the last address it added
    let forwarded =
        request.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok()?.rsplit(',').next()?.trim().parse().ok());
    let visitor = if from.ip().is_loopback() { forwarded.unwrap_or(from.ip()) } else { from.ip() };
    if app.too_many(visitor) {
        return (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "problem": "That's a lot at once. Please wait a minute." })))
            .into_response();
    }
    next.run(request).await
}

async fn status(State(app): State<Arc<App>>) -> Result<Response, Problem> {
    Ok(Json(app.book.status()?).into_response())
}

async fn cards(State(app): State<Arc<App>>) -> Result<Response, Problem> {
    Ok(Json(app.book.cards()?).into_response())
}

async fn file(State(app): State<Arc<App>>) -> Response {
    match app.book.file() {
        Some(file) => ([(header::CONTENT_TYPE, "application/octet-stream")], file.bytes.to_vec()).into_response(),
        None => not_yet("No block can be voted from yet."),
    }
}

#[derive(Deserialize)]
struct NewCard {
    home: String,
    seat: String,
}

async fn register(State(app): State<Arc<App>>, Json(card): Json<NewCard>) -> Result<Response, Problem> {
    let (home, seat) = (address::read(&card.home)?, address::read(&card.seat)?);
    let book = app.book.clone();
    let (made, terms) = tokio::task::spawn_blocking(move || book.register(&home, &seat)).await??;
    Ok(Json(json!({ "address": address::show(&made), "terms": terms })).into_response())
}

async fn cast(State(app): State<Arc<App>>, bytes: Bytes) -> Result<Response, Problem> {
    let Ok(_place) = app.waiting.try_acquire() else {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "problem": "The box is busy. Please try again in a moment." })),
        )
            .into_response());
    };
    let _turn = app.checking.acquire().await?;
    let book = app.book.clone();
    Ok(match tokio::task::spawn_blocking(move || book.cast(&bytes)).await?? {
        None => StatusCode::NO_CONTENT.into_response(),
        Some(sequence) => {
            let problem = "This card has already voted. To change a vote, send a newer one.";
            (StatusCode::CONFLICT, Json(json!({ "problem": problem, "sequence": sequence }))).into_response()
        }
    })
}

async fn results(State(app): State<Arc<App>>) -> Result<Response, Problem> {
    Ok(app.book.results()?.map_or_else(|| not_yet("The box opens when voting closes."), |r| Json(r).into_response()))
}

async fn ballot(State(app): State<Arc<App>>, Path(tag): Path<String>) -> Result<Response, Problem> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(&tag, &mut bytes)?;
    Ok(app.book.ballot(&bytes)?.map_or_else(|| not_yet("There is no such ballot to show."), |b| b.into_response()))
}

#[derive(Deserialize)]
struct Pay {
    address: String,
    micronoid: u64,
}

/// Rehearsals only, and only after the vote: which of our own voters cast which ballot. What a visitor did isn't in
/// there, because we don't know it.
async fn pretend_voters(State(app): State<Arc<App>>) -> Result<Response, Problem> {
    let Some(chain) = app.pretend.as_ref().filter(|_| matches!(app.book.results(), Ok(Some(_)))) else {
        return Ok(not_yet("There is nothing to tell."));
    };
    let voters = chain.ours().into_iter().map(|(card, tag)| json!({ "card": address::show(&card), "tag": hex::encode(tag) }));
    Ok(Json(voters.collect::<Vec<_>>()).into_response())
}

/// Rehearsals only: pays a card with pretend coins.
async fn pretend(State(app): State<Arc<App>>, Json(pay): Json<Pay>) -> Result<Response, Problem> {
    let Some(chain) = &app.pretend else { return Ok(not_yet("This is a real ballot.")) };
    chain.visit(address::read(&pay.address)?, pay.micronoid.min(1_000_000_000));
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Rehearsals only: what a block explorer would say, in the same shape.
async fn pretend_block(State(app): State<Arc<App>>, Path(height): Path<u64>) -> Result<Response, Problem> {
    let block = match &app.pretend {
        Some(chain) => (&**chain as &dyn crate::node::Node).block(height)?,
        None => None,
    };
    Ok(block.map_or_else(
        || not_yet("There is no such block."),
        |b| Json(json!({ "height": b.height, "hash": hex::encode(b.hash), "state_root": hex::encode(b.root) })).into_response(),
    ))
}
