//! A static file is compressed one time, and the compressed bytes stay in
//! memory (ADR 0036).

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs::File;
use std::future::ready;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::Router;
use axum::body::{Body, Bytes, HttpBody as _, to_bytes};
use axum::extract::Request;
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, SET_COOKIE,
    VARY,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse as _, Response};
use sha2::{Digest as _, Sha256};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tower::{Layer as _, ServiceExt as _, service_fn};
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;

use crate::assets::IMMUTABLE;

#[cfg(test)]
mod tests;

/// The level of Brotli and of gzip. A file is compressed one time, so it can
/// cost more than the level of a page. Brotli 9 is little smaller and takes
/// about 30 MB more memory (ADR 0036).
const LEVEL: CompressionLevel = CompressionLevel::Precise(6);

/// A larger file gets its SHA-256 away from the threads that answer requests.
const HASH_HERE: usize = 64 << 10;

/// The bytes of a static file that Weave read, on the answer that sends them.
#[derive(Clone)]
pub(crate) struct StaticFile {
    pub(crate) bytes: Bytes,
    /// The `.br` file beside a file of `/_weave/` (ADR 0039).
    pub(crate) brotli: Option<PathBuf>,
}

/// How much memory and work the cache may use.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// The compressed bytes that stay.
    pub(crate) bytes: usize,
    pub(crate) entries: usize,
    /// The largest plain file that is kept.
    pub(crate) file: usize,
    /// The files that are compressed at the same time.
    pub(crate) jobs: usize,
    /// The plain bytes of the files that are compressed or wait for it.
    pub(crate) waiting: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 32 << 20,
            entries: 1024,
            file: 8 << 20,
            jobs: 2,
            waiting: 32 << 20,
        }
    }
}

/// The SHA-256 of the plain bytes, the encoding, and the path of the possible
/// `.br` file (`None` for `public/` and Surface, ADR 0039).
type Key = ([u8; 32], HeaderValue, Option<PathBuf>);

enum Slot {
    /// One task compresses the file.
    Pending(watch::Receiver<Option<Bytes>>),
    Ready {
        bytes: Bytes,
        used: u64,
    },
}

#[derive(Default)]
struct Slots {
    map: HashMap<Key, Slot>,
    /// Counts the uses, to find the entry that was used longest ago.
    uses: u64,
    /// The plain bytes of the files of the pending slots.
    waiting: usize,
}

impl Slots {
    /// The number and the compressed bytes of the files that are kept.
    fn kept(&self) -> (usize, usize) {
        self.map
            .values()
            .fold((0, 0), |(count, total), slot| match slot {
                Slot::Ready { bytes, .. } => (count + 1, total + bytes.len()),
                Slot::Pending(_) => (count, total),
            })
    }

    /// Removes the file that was used longest ago.
    fn evict(&mut self) {
        let oldest = self
            .map
            .iter()
            .filter_map(|(key, slot)| match slot {
                Slot::Ready { used, .. } => Some((*used, key)),
                Slot::Pending(_) => None,
            })
            .min_by_key(|(used, _)| *used)
            .map(|(_, key)| key.clone());
        if let Some(key) = oldest {
            self.map.remove(&key);
        }
    }
}

/// The room of one task. When the task ends without its bytes (it failed, or
/// its runtime stopped), the slot goes too, and a later request tries again.
struct Unfinished {
    cache: Arc<Cache>,
    key: Option<Key>,
    /// The plain bytes that the task holds.
    length: usize,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        let mut slots = self.cache.slots();
        slots.waiting -= self.length;
        if let Some(key) = self.key.take() {
            slots.map.remove(&key);
        }
    }
}

/// The compressed static files of one router.
pub(crate) struct Cache {
    /// The prefix that the router is nested under, or nothing.
    nest: String,
    limits: Limits,
    permits: Arc<Semaphore>,
    slots: Mutex<Slots>,
    #[cfg(test)]
    encodes: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    brotli_reads: std::sync::atomic::AtomicUsize,
}

impl Cache {
    pub(crate) fn new(nest: String, limits: Limits) -> Arc<Self> {
        Arc::new(Self {
            nest,
            limits,
            permits: Arc::new(Semaphore::new(limits.jobs)),
            slots: Mutex::default(),
            #[cfg(test)]
            encodes: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            brotli_reads: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Puts the cache around `router`. The compression layer of the app goes
    /// around the cache: it leaves an answer with `content-encoding` as it is.
    pub(crate) fn wrap(self: &Arc<Self>, router: Router) -> Router {
        let cache = Arc::clone(self);
        router.layer(from_fn(move |request: Request, next: Next| {
            Arc::clone(&cache).answer(request, next)
        }))
    }

    /// The answer of `next`, compressed from the cache when it is a public
    /// static file.
    async fn answer(self: Arc<Self>, request: Request, next: Next) -> Response {
        let accepted: Vec<HeaderValue> = request
            .headers()
            .get_all(ACCEPT_ENCODING)
            .iter()
            .cloned()
            .collect();
        if request.method() != Method::GET || accepted.is_empty() {
            return next.run(request).await;
        }
        let surface = request
            .uri()
            .path()
            .strip_prefix(&self.nest)
            .is_some_and(|path| path.starts_with("/_surface/"));
        let mut response = next.run(request).await;
        let file = response.extensions_mut().remove::<StaticFile>();
        let immutable = response
            .headers()
            .get(CACHE_CONTROL)
            .is_some_and(|value| value == IMMUTABLE);
        let fits = response
            .body()
            .size_hint()
            .exact()
            .is_some_and(|length| length <= self.limits.file as u64);
        let wanted = file.is_some() || (surface && immutable);
        if !(wanted && fits && is_public(&response)) {
            return response;
        }
        let (parts, body) = response.into_parts();
        let Ok(plain) = to_bytes(body, self.limits.file).await else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        // A middleware can write other bytes: they can be those of one reader.
        if file.as_ref().is_some_and(|file| file.bytes != plain) {
            return Response::from_parts(parts, Body::from(plain));
        }
        let (mut head, body) = negotiate(&parts.headers, &plain, &accepted)
            .await
            .into_parts();
        head.extensions = parts.extensions.clone();
        let Some(encoding) = head.headers.get(CONTENT_ENCODING).cloned() else {
            // Not to be compressed: an image, a small file, or no encoding
            // that the client accepts.
            return Response::from_parts(head, body);
        };
        let precompressed = (encoding == "br")
            .then(|| file.and_then(|file| file.brotli))
            .flatten();
        let Some(hash) = sha256(plain.clone()).await else {
            return Response::from_parts(parts, Body::from(plain));
        };
        match self
            .compressed(
                (hash, encoding, precompressed.clone()),
                plain.clone(),
                body,
                precompressed,
            )
            .await
        {
            Some(bytes) => {
                head.headers
                    .insert(CONTENT_LENGTH, HeaderValue::from(bytes.len()));
                Response::from_parts(head, Body::from(bytes))
            }
            None => Response::from_parts(parts, Body::from(plain)),
        }
    }

    /// The kept bytes of `key`, or those of `precompressed` or `body`, which
    /// one task reads for all requests that want them. `None` when that task
    /// fails, or when too many bytes wait already: then the request is
    /// compressed on its own.
    async fn compressed(
        self: &Arc<Self>,
        key: Key,
        plain: Bytes,
        body: Body,
        precompressed: Option<PathBuf>,
    ) -> Option<Bytes> {
        let length = plain.len();
        let (mut ready, task) = {
            let mut slots = self.slots();
            slots.uses += 1;
            let now = slots.uses;
            match slots.map.get_mut(&key) {
                Some(Slot::Ready { bytes, used }) => {
                    *used = now;
                    return Some(bytes.clone());
                }
                Some(Slot::Pending(ready)) => (ready.clone(), None),
                None => {
                    if slots.waiting.saturating_add(length) > self.limits.waiting {
                        return None;
                    }
                    slots.waiting += length;
                    let (done, ready) = watch::channel(None);
                    slots.map.insert(key.clone(), Slot::Pending(ready.clone()));
                    let unfinished = Unfinished {
                        cache: Arc::clone(self),
                        key: Some(key),
                        length,
                    };
                    (
                        ready,
                        Some(compress(unfinished, body, plain, precompressed, done)),
                    )
                }
            }
        };
        // A task of its own: a client that goes away does not stop it. It is
        // spawned without the lock: a runtime that stops drops it at once,
        // and that takes the lock.
        if let Some(task) = task {
            tokio::spawn(task);
        }
        ready.wait_for(Option::is_some).await.ok()?.clone()
    }

    fn keep(&self, key: Key, bytes: Bytes) {
        let mut slots = self.slots();
        if bytes.len() > self.limits.bytes {
            slots.map.remove(&key);
            return;
        }
        slots.uses += 1;
        let used = slots.uses;
        slots.map.insert(key, Slot::Ready { bytes, used });
        loop {
            let (count, total) = slots.kept();
            if count <= self.limits.entries && total <= self.limits.bytes {
                return;
            }
            slots.evict();
        }
    }

    fn slots(&self) -> MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many files were compressed.
    #[cfg(test)]
    fn encodes(&self) -> usize {
        self.encodes.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many times a `.br` file was checked.
    #[cfg(test)]
    fn brotli_reads(&self) -> usize {
        self.brotli_reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The number and the compressed bytes of the files that are kept.
    #[cfg(test)]
    fn kept(&self) -> (usize, usize) {
        self.slots().kept()
    }
}

/// Reads a verified `.br` file or the compressed `body` on a blocking thread,
/// keeps the bytes and gives them to the requests that wait.
async fn compress(
    mut unfinished: Unfinished,
    body: Body,
    plain: Bytes,
    precompressed: Option<PathBuf>,
    done: watch::Sender<Option<Bytes>>,
) {
    let cache = Arc::clone(&unfinished.cache);
    let Ok(_permit) = cache.permits.acquire().await else {
        return;
    };
    let runtime = Handle::current();
    #[cfg(test)]
    let worker = Arc::clone(&cache);
    let read = tokio::task::spawn_blocking(move || {
        if let Some(path) = precompressed {
            #[cfg(test)]
            worker
                .brotli_reads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match read_brotli(&path, &plain) {
                Ok(Some(bytes)) => return Ok(Bytes::from(bytes)),
                Ok(None) => {}
                Err(reason) => {
                    eprintln!(
                        "weave: {}: {reason}; compressing the file instead",
                        path.display()
                    );
                }
            }
        }
        // The encoder works while the body is read.
        let bytes = runtime.block_on(to_bytes(body, usize::MAX))?;
        #[cfg(test)]
        worker
            .encodes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok::<_, axum::Error>(bytes)
    });
    let Ok(Ok(bytes)) = read.await else {
        return;
    };
    if let Some(key) = unfinished.key.take() {
        cache.keep(key, bytes.clone());
    }
    // The room is free before a request that waits goes on.
    drop(unfinished);
    // No receiver: each client went away.
    let _ = done.send(Some(bytes));
}

/// Reads `path` when it is a plain file smaller than `plain` that decompresses
/// to `plain` with no bytes left over (ADR 0039). `Ok(None)` means no file.
fn read_brotli(path: &Path, plain: &[u8]) -> Result<Option<Vec<u8>>, &'static str> {
    let metadata = match std::fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("it cannot be read"),
        Ok(metadata) => metadata,
    };
    // Opening a pipe would block the worker thread.
    if !metadata.is_file() {
        return Err("it is not a file");
    }
    if metadata.len() >= plain.len() as u64 {
        return Err("it is not smaller than its file");
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(plain.len() as u64).read_to_end(&mut bytes))
        .map_err(|_| "it cannot be read")?;
    if bytes.len() >= plain.len() {
        return Err("it is not smaller than its file");
    }
    decompresses_to(&bytes, plain)?;
    Ok(Some(bytes))
}

/// Checks that `compressed` decodes to exactly `plain`, stopping on the first
/// extra or different byte. Checks consumed input directly because
/// `brotli::Decompressor` misses trailing bytes at its buffer boundary.
fn decompresses_to(compressed: &[u8], plain: &[u8]) -> Result<(), &'static str> {
    let mut state = brotli::BrotliState::new_strict(
        brotli::reader::StandardAlloc::default(),
        brotli::reader::StandardAlloc::default(),
        brotli::reader::StandardAlloc::default(),
    );
    let mut available_in = compressed.len();
    let mut input_offset = 0;
    let mut total_out = 0;
    let mut done = 0usize;
    let mut output = [0u8; 4096];
    loop {
        let mut available_out = output.len();
        let mut output_offset = 0;
        let result = brotli::BrotliDecompressStream(
            &mut available_in,
            &mut input_offset,
            compressed,
            &mut available_out,
            &mut output_offset,
            &mut output,
            &mut total_out,
            &mut state,
        );
        let chunk = &output[..output_offset];
        let end = done.saturating_add(chunk.len());
        if end > plain.len() {
            return Err("it is larger than its file");
        }
        if plain[done..end] != *chunk {
            return Err("it does not match its file");
        }
        done = end;
        match result {
            brotli::BrotliResult::ResultSuccess => {
                if done != plain.len() {
                    return Err("it does not match its file");
                }
                if input_offset != compressed.len() || available_in != 0 {
                    return Err("it has bytes after its end");
                }
                return Ok(());
            }
            brotli::BrotliResult::NeedsMoreOutput => continue,
            brotli::BrotliResult::NeedsMoreInput => {
                return Err("it ends before the end of its stream");
            }
            brotli::BrotliResult::ResultFailure => {
                return Err("it is not valid Brotli");
            }
        }
    }
}

/// What the compression of `tower-http` answers for `plain` with these
/// headers: it chooses the encoding and writes the headers. Its body does the
/// work only when somebody reads it.
async fn negotiate(headers: &HeaderMap, plain: &Bytes, accepted: &[HeaderValue]) -> Response {
    let mut request = axum::http::Request::new(());
    for value in accepted {
        request.headers_mut().append(ACCEPT_ENCODING, value.clone());
    }
    let service = service_fn(|_: axum::http::Request<()>| {
        let mut response = Response::new(Body::from(plain.clone()));
        *response.headers_mut() = headers.clone();
        ready(Ok::<_, Infallible>(response))
    });
    match CompressionLayer::new()
        .quality(LEVEL)
        .layer(service)
        .oneshot(request)
        .await
    {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    }
}

/// Whether the answer is the same for each reader.
fn is_public(response: &Response) -> bool {
    let headers = response.headers();
    // Whether no part of the header `name` is one of `words`.
    let without = |name, words: [&str; 2]| {
        headers.get_all(name).iter().all(|value| {
            value.to_str().is_ok_and(|value| {
                value.split(',').all(|part| {
                    let part = part.split('=').next().unwrap_or_default().trim();
                    !words.iter().any(|word| part.eq_ignore_ascii_case(word))
                })
            })
        })
    };
    response.status() == StatusCode::OK
        && ![SET_COOKIE, CONTENT_ENCODING, CONTENT_RANGE]
            .iter()
            .any(|name| headers.contains_key(name))
        && without(CACHE_CONTROL, ["private", "no-store"])
        && without(VARY, ["cookie", "*"])
}

/// `None` when the task that makes the hash fails.
async fn sha256(bytes: Bytes) -> Option<[u8; 32]> {
    let length = bytes.len();
    let hash = move || <[u8; 32]>::from(Sha256::digest(&bytes));
    if length <= HASH_HERE {
        Some(hash())
    } else {
        tokio::task::spawn_blocking(hash).await.ok()
    }
}
